use std::cell::{
   Cell,
   RefCell,
};

use serde::{
   Deserialize,
   de::DeserializeOwned,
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
   host::current_user,
   http,
   types::Icon,
   ui::{
      Action,
      Choice,
      MessageAction,
      PickedFile,
      add_message_action,
      pick_file,
      toast,
   },
};

const MOST: usize = 10;

thread_local! {
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
   static BUSY: Cell<bool> = const { Cell::new(false) };
}

#[derive(Deserialize)]
struct Slots {
   attachments: Vec<Slot>,
}

#[derive(Deserialize)]
struct Slot {
   upload_url:      String,
   upload_filename: String,
}

#[derive(Deserialize)]
struct Posted {
   id:          String,
   attachments: Vec<Kept>,
}

#[derive(Deserialize)]
struct Kept {
   id: String,
}

fn decode<T: DeserializeOwned>(status: u16, body: &str) -> Result<T, String> {
   if !(200..300).contains(&status) {
      return Err(format!("Discord returned HTTP {status}"));
   }
   serde_json::from_str(body).map_err(|err| format!("unreadable reply: {err}"))
}

async fn write(method: WriteMethod, path: String, body: &Value) -> Result<(u16, String), String> {
   let response = send(Write {
      method,
      path,
      body: Some(body.to_string()),
   })
   .await
   .map_err(|err| format!("{err:?}"))?;
   Ok((response.status, response.body))
}

async fn upload(channel: u64, file: PickedFile) -> Result<(String, String), String> {
   let body = json!({"files": [{
      "filename": file.filename,
      "file_size": file.bytes.len(),
      "id": "0",
      "is_clip": false,
   }]});
   let path = format!("/channels/{channel}/attachments");
   let (status, reply) = write(WriteMethod::Post, path, &body).await?;
   let slot = decode::<Slots>(status, &reply)?
      .attachments
      .into_iter()
      .next()
      .ok_or("Discord gave no place to upload to")?;
   if !slot.upload_url.starts_with("https://") {
      return Err("Discord gave an upload address that is not https".to_owned());
   }
   let response = http::fetch(http::Request {
      method:  http::Method::Put,
      url:     slot.upload_url,
      headers: vec![("Content-Type".to_owned(), file.content_type)],
      body:    Some(file.bytes),
   })
   .await
   .map_err(|err| format!("the upload failed: {err:?}"))?;
   if !(200..300).contains(&response.status) {
      return Err(format!("the upload returned HTTP {}", response.status));
   }
   Ok((file.filename, slot.upload_filename))
}

async fn current(channel: u64, message: u64) -> Result<Vec<Kept>, String> {
   let response = get(format!(
      "/channels/{channel}/messages?around={message}&limit=1"
   ))
   .await
   .map_err(|err| format!("{err:?}"))?;
   decode::<Vec<Posted>>(response.status, &response.body)?
      .into_iter()
      .find(|posted| posted.id == message.to_string())
      .map(|posted| posted.attachments)
      .ok_or_else(|| "the message is gone".to_owned())
}

async fn attach(channel: u64, message: u64, file: PickedFile) -> Result<(), String> {
   let (filename, uploaded) = upload(channel, file).await?;
   let kept = current(channel, message).await?;
   if kept.len() >= MOST {
      return Err(format!("the message already has {MOST} attachments"));
   }
   let mut attachments = kept
      .iter()
      .map(|kept| json!({"id": kept.id}))
      .collect::<Vec<_>>();
   attachments.push(json!({"id": "0", "filename": filename, "uploaded_filename": uploaded}));
   let path = format!("/channels/{channel}/messages/{message}");
   let body = json!({"attachments": attachments});
   let (status, reply) = write(WriteMethod::Patch, path, &body).await?;
   decode::<Value>(status, &reply).map(|_| ())
}

async fn pick_and_attach(channel: u64, message: u64) {
   let Some(file) = pick_file().await else {
      return;
   };
   toast("Uploading, this can take a while");
   match attach(channel, message, file).await {
      Ok(()) => toast("Attachment added"),
      Err(why) => toast(&format!("Could not add the attachment: {why}")),
   }
}

struct AddAttachments;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_write, http],
   description: "Adds Add Attachment to your messages' menu, to attach files to what you already sent (Desktop)",
   version: "1.0.0",
   author: "Lumap, Andrew",
)]
impl Plugin for AddAttachments {
   async fn init() -> Result<(), String> {
      let row = add_message_action(0, &MessageAction {
         row:         Choice {
            label:  "Add Attachment".to_owned(),
            icon:   Some(Icon::Mana("Upload".to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: true,
         children:    Vec::new(),
      })
      .map_err(|err| err.name().to_owned())?;
      ROW.set(Some(row));
      Ok(())
   }

   fn action_visible(_tag: u32, message: &Message) -> bool {
      let author = message.author().and_then(|author| author.id());
      author.is_some() && author == current_user() && message.attachments().len() < MOST
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      let (Some(channel), Some(message)) = (message.channel(), message.id()) else {
         return;
      };
      if BUSY.replace(true) {
         toast("An attachment is already being added");
         return;
      }
      pick_and_attach(channel, message).await;
      BUSY.set(false);
   }
}
