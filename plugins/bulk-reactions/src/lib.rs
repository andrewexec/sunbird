use std::cell::{
   Cell,
   RefCell,
};

use sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   entities::Message,
   host::sleep,
   json::Value,
   types::Icon,
   ui::{
      Action,
      Choice,
      MessageAction,
      add_message_action,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "emoji",
      title = "Emoji",
      description = "An emoji, or a server's as name:id. Removing with this empty takes off all of yours",
      default = "👍"
   )]
   emoji: String,
   #[setting(
      key = "count",
      title = "How many messages",
      description = "The picked message and those after it, at most 500",
      default = 25.0
   )]
   count: f64,
}

const GAP_MS: u32 = 600;
const TRIES: u32 = 8;

thread_local! {
   static ROW: RefCell<Option<Action>> = const { RefCell::new(None) };
   static BUSY: Cell<bool> = const { Cell::new(false) };
   static STOP: Cell<bool> = const { Cell::new(false) };
}

fn encoded(typed: &str) -> String {
   let emoji = typed
      .trim()
      .trim_start_matches('<')
      .trim_start_matches("a:")
      .trim_start_matches(':')
      .trim_end_matches('>');
   emoji
      .bytes()
      .map(|byte| {
         if byte.is_ascii_alphanumeric() || byte == b'_' {
            char::from(byte).to_string()
         } else {
            format!("%{byte:02X}")
         }
      })
      .collect()
}

async fn react(method: WriteMethod, path: &str) -> bool {
   for _ in 0..TRIES {
      let Ok(response) = send(Write {
         method,
         path: path.to_owned(),
         body: None,
      })
      .await
      else {
         return false;
      };
      if response.status != 429 {
         return (200..300).contains(&response.status);
      }
      let seconds = Value::parse(&response.body)
         .and_then(|body| body.get("retry_after"))
         .and_then(|after| after.number())
         .unwrap_or_default();
      #[expect(
         clippy::cast_possible_truncation,
         clippy::cast_sign_loss,
         reason = "clamped to a minute"
      )]
      sleep((seconds.clamp(1.0, 60.0) * 1000.0) as u32).await;
   }
   false
}

fn mine(message: &Value) -> Vec<String> {
   let Some(reactions) = message.get("reactions") else {
      return Vec::new();
   };
   reactions
      .items()
      .iter()
      .filter(|reaction| reaction.get("me").and_then(|me| me.boolean()) == Some(true))
      .filter_map(|reaction| {
         let emoji = reaction.get("emoji")?;
         let name = emoji.get("name")?.text()?;
         Some(match emoji.get("id").and_then(|id| id.unsigned()) {
            Some(id) => encoded(&format!("{name}:{id}")),
            None => encoded(&name),
         })
      })
      .collect()
}

async fn run(channel: u64, first: u64, adding: bool) -> Result<(u64, u64), String> {
   let options = Options::load();
   let emoji = encoded(&options.emoji);
   if adding && emoji.is_empty() {
      return Err("Set an emoji first".to_owned());
   }
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped"
   )]
   let mut left = options.count.clamp(1.0, 500.0) as usize;
   let (mut done, mut refused) = (0, 0);
   let mut after = first.saturating_sub(1);
   while left > 0 && !STOP.get() {
      let response = get(format!("/channels/{channel}/messages?after={after}&limit=100"))
         .await
         .map_err(|err| format!("{err:?}"))?;
      if response.status != 200 {
         return Err(format!("Discord returned HTTP {}", response.status));
      }
      let body = Value::parse(&response.body).ok_or("unreadable messages")?;
      let mut messages = body
         .items()
         .into_iter()
         .filter_map(|message| Some((message.get("id")?.unsigned()?, message)))
         .collect::<Vec<_>>();
      messages.sort_unstable_by_key(|(id, _)| *id);
      let Some(&(newest, _)) = messages.last() else {
         break;
      };
      after = newest;
      for (id, message) in messages.into_iter().take(left) {
         left -= 1;
         let changes = if adding {
            vec![emoji.clone()]
         } else {
            let mut own = mine(&message);
            own.retain(|own| emoji.is_empty() || *own == emoji);
            own
         };
         for change in changes {
            if STOP.get() {
               return Ok((done, refused));
            }
            let method = if adding {
               WriteMethod::Put
            } else {
               WriteMethod::Delete
            };
            let path = format!("/channels/{channel}/messages/{id}/reactions/{change}/@me");
            if react(method, &path).await {
               done += 1;
            } else {
               refused += 1;
            }
            sleep(GAP_MS).await;
         }
      }
   }
   Ok((done, refused))
}

struct BulkReactions;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_write],
   settings: Options,
   description: "Adds or removes your reaction on many messages from the message menu (Desktop)",
   version: "1.0.0",
   author: "Andrew",
)]
impl Plugin for BulkReactions {
   async fn init() -> Result<(), String> {
      let choice = |label: &str| {
         Choice {
            label:  label.to_owned(),
            icon:   None,
            danger: false,
         }
      };
      let row = add_message_action(0, &MessageAction {
         row:         Choice {
            label:  "Bulk Reactions".to_owned(),
            icon:   Some(Icon::Mana("Reaction".to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: false,
         children:    vec![
            choice("React From Here"),
            choice("Remove Mine From Here"),
            choice("Stop"),
         ],
      })
      .map_err(|err| err.name().to_owned())?;
      ROW.set(Some(row));
      Ok(())
   }

   async fn message_action(_tag: u32, child: Option<u32>, message: &Message) {
      let adding = match child {
         Some(0) => true,
         Some(1) => false,
         Some(2) => {
            STOP.set(true);
            return;
         },
         _ => return,
      };
      let (Some(channel), Some(id)) = (message.channel(), message.id()) else {
         return;
      };
      if BUSY.replace(true) {
         toast("Reactions are already running");
         return;
      }
      STOP.set(false);
      toast("Working on reactions");
      let verb = if adding { "Added" } else { "Removed" };
      toast(&match run(channel, id, adding).await {
         Ok((done, 0)) => format!("{verb} {done} reactions"),
         Ok((done, refused)) => format!("{verb} {done} reactions, Discord refused {refused}"),
         Err(why) => format!("Bulk Reactions: {why}"),
      });
      BUSY.set(false);
   }
}
