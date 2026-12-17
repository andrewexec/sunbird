mod audio;
mod ogg;

use std::cell::{
   Cell,
   RefCell,
};

use serde_json::{
   Value,
   json,
};
use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
   http,
   types::Icon,
   ui::{
      Action,
      Choice,
      MenuTarget,
      MessageAction,
      PickedFile,
      add_menu_action,
      add_message_action,
      current_place,
      pick_file,
      start_voice_record,
      toast,
   },
};

const NAME: &str = "voice-message.ogg";
const VOICE_FLAG: u32 = 1 << 13;

thread_local! {
   static ROWS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
   static BUSY: Cell<bool> = const { Cell::new(false) };
}

fn parsed(status: u16, body: &str) -> Result<Value, String> {
   if !(200..300).contains(&status) {
      return Err(format!("Discord returned HTTP {status}"));
   }
   serde_json::from_str(body).map_err(|err| format!("unreadable reply: {err}"))
}

async fn post(path: String, body: &Value) -> Result<Value, String> {
   let response = send(Write {
      method: WriteMethod::Post,
      path,
      body: Some(body.to_string()),
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   parsed(response.status, &response.body)
}

async fn upload(channel: u64, bytes: Vec<u8>) -> Result<String, String> {
   let body = json!({"files": [{
      "filename": NAME,
      "file_size": bytes.len(),
      "id": "0",
      "is_clip": false,
   }]});
   let reply = post(format!("/channels/{channel}/attachments"), &body).await?;
   let slot = &reply["attachments"][0];
   let (Some(url), Some(uploaded)) = (slot["upload_url"].as_str(), slot["upload_filename"].as_str())
   else {
      return Err("Discord gave no place to upload to".to_owned());
   };
   if !url.starts_with("https://") {
      return Err("Discord gave an upload address that is not https".to_owned());
   }
   let response = http::fetch(http::Request {
      method:  http::Method::Put,
      url:     url.to_owned(),
      headers: vec![("Content-Type".to_owned(), "audio/ogg".to_owned())],
      body:    Some(bytes),
   })
   .await
   .map_err(|err| format!("the upload failed: {err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("the upload returned HTTP {}", response.status));
   }
   Ok(uploaded.to_owned())
}

async fn deliver(channel: u64, reply_to: Option<u64>, file: PickedFile) -> Result<(), String> {
   let voice = ogg::read(&file.bytes)
      .or_else(|| audio::read(&file.bytes, &file.filename))
      .ok_or("pick an audio file (MP3, WAV, FLAC, Ogg, M4A/AAC)")?;
   let uploaded = upload(channel, file.bytes).await?;
   let mut body = json!({
      "flags": VOICE_FLAG,
      "attachments": [{
         "id": "0",
         "filename": NAME,
         "uploaded_filename": uploaded,
         "duration_secs": voice.seconds,
         "waveform": voice.waveform,
      }],
   });
   if let Some(message) = reply_to {
      body["message_reference"] = json!({"message_id": message.to_string()});
   }
   post(format!("/channels/{channel}/messages"), &body)
      .await
      .map(|_| ())
}

async fn start(channel: u64, reply_to: Option<u64>) {
   if BUSY.replace(true) {
      toast("A voice message is already being sent");
      return;
   }
   if let Some(file) = pick_file().await {
      toast("Sending voice message");
      if let Err(why) = deliver(channel, reply_to, file).await {
         toast(&format!("Could not send the voice message: {why}"));
      }
   }
   BUSY.set(false);
}

async fn dm(user: u64) -> Result<u64, String> {
   let response = get("/users/@me/channels".to_owned())
      .await
      .map_err(|err| format!("{err:?}"))?;
   let user = user.to_string();
   parsed(response.status, &response.body)?
      .as_array()
      .into_iter()
      .flatten()
      .find(|channel| {
         channel["type"] == 1
            && channel["recipients"]
               .as_array()
               .is_some_and(|people| people.iter().any(|one| one["id"] == user.as_str()))
      })
      .and_then(|channel| channel["id"].as_str()?.parse().ok())
      .ok_or_else(|| "you have no open DM with them".to_owned())
}

fn row(label: &str) -> MessageAction {
   MessageAction {
      row:         Choice {
         label:  label.to_owned(),
         icon:   Some(Icon::Mana("Microphone".to_owned())),
         danger: false,
      },
      priority:    0,
      conditional: false,
      children:    Vec::new(),
   }
}

fn reply_row() -> MessageAction {
   let mut row = row("Reply With Voice Message");
   row.children = vec![
      Choice {
         label:  "Record".to_owned(),
         icon:   Some(Icon::Mana("Microphone".to_owned())),
         danger: false,
      },
      Choice {
         label:  "Upload Audio".to_owned(),
         icon:   Some(Icon::Mana("Upload".to_owned())),
         danger: false,
      },
   ];
   row
}

struct VoiceMessages;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_write, http],
   description: "Sends an audio file as a voice message from the + menu, or a channel, DM or message menu (Desktop)",
   version: "1.0.0",
   author: "Vendicated, Vap, Nickyux, Andrew",
)]
impl Plugin for VoiceMessages {
   async fn init() -> Result<(), String> {
      let mut rows = vec![
         add_message_action(0, &reply_row())
            .map_err(|err| err.name().to_owned())?,
      ];
      for target in [MenuTarget::Attach, MenuTarget::Channel, MenuTarget::User] {
         rows.push(
            add_menu_action(0, target, &row("Send Voice Message"))
               .map_err(|err| err.name().to_owned())?,
         );
      }
      ROWS.set(rows);
      Ok(())
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, target: MenuTarget, id: u64) {
      let channel = if target == MenuTarget::Attach {
         match current_place().channel {
            Some(channel) => channel,
            None => return toast("Open a channel first"),
         }
      } else if target == MenuTarget::User {
         match dm(id).await {
            Ok(channel) => channel,
            Err(why) => return toast(&format!("Could not send the voice message: {why}")),
         }
      } else {
         id
      };
      start(channel, None).await;
   }

   async fn message_action(_tag: u32, child: Option<u32>, message: &Message) {
      if child == Some(0) {
         if let Err(err) = start_voice_record() {
            toast(&format!("Could not start recording: {}", err.name()));
         }
         return;
      }
      if let Some(channel) = message.channel() {
         start(channel, message.id()).await;
      }
   }
}
