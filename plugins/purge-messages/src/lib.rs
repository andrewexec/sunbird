mod job;
mod options;
mod search;

use std::cell::RefCell;

use search::Scope;
use sunbird::plugin::{
   entities::Message,
   types::Icon,
   ui::{
      Action,
      Choice,
      MenuTarget,
      MessageAction,
      add_menu_action,
      add_message_action,
      toast,
   },
};

#[derive(sunbird_sdk::Choice, Clone, Copy, PartialEq, Eq)]
enum Mode {
   #[choice(value = "delete", label = "Delete messages")]
   Delete,
   #[choice(value = "strip", label = "Remove attachments, keep the text")]
   Strip,
   #[choice(value = "replace", label = "Replace the text")]
   Replace,
}

#[derive(sunbird_sdk::Choice, Clone, Copy, PartialEq, Eq)]
enum Has {
   #[choice(value = "any", label = "Anything")]
   Any,
   #[choice(value = "file", label = "A file")]
   File,
   #[choice(value = "link", label = "A link")]
   Link,
   #[choice(value = "image", label = "An image")]
   Image,
   #[choice(value = "video", label = "A video")]
   Video,
   #[choice(value = "sound", label = "A sound")]
   Sound,
   #[choice(value = "sticker", label = "A sticker")]
   Sticker,
   #[choice(value = "embed", label = "An embed")]
   Embed,
}

impl Has {
   const fn query(self) -> Option<&'static str> {
      match self {
         Self::Any => None,
         Self::File => Some("file"),
         Self::Link => Some("link"),
         Self::Image => Some("image"),
         Self::Video => Some("video"),
         Self::Sound => Some("sound"),
         Self::Sticker => Some("sticker"),
         Self::Embed => Some("embed"),
      }
   }
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "mode",
      title = "What a purge does",
      description = "To each of your messages that matches",
      default = Mode::Delete
   )]
   mode:        Mode,
   #[setting(
      key = "replacement",
      title = "Replacement text",
      description = "What messages are edited to when replacing",
      default = ""
   )]
   replacement: String,
   #[setting(
      key = "contains",
      title = "Only messages containing",
      description = "Empty matches every message",
      default = ""
   )]
   contains:    String,
   #[setting(
      key = "has",
      title = "Only messages with",
      description = "A kind of content the message holds",
      default = Has::Any
   )]
   has:         Has,
   #[setting(
      key = "from",
      title = "Sent on or after",
      description = "A date as YYYY-MM-DD, or empty",
      default = ""
   )]
   from:        String,
   #[setting(
      key = "to",
      title = "Sent on or before",
      description = "A date as YYYY-MM-DD, or empty",
      default = ""
   )]
   to:          String,
   #[setting(
      key = "keepPinned",
      title = "Keep pinned messages",
      description = "Leaves your pinned messages alone",
      default = true
   )]
   keep_pinned: bool,
   #[setting(
      key = "keepFiles",
      title = "Keep messages with files or links",
      description = "Deletes or edits only plain text",
      default = false
   )]
   keep_files:  bool,
}

const MAIN: u32 = 0;
const QUEUE: u32 = 1;
const HERE: u32 = 2;

thread_local! {
   static ROWS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
}

fn choice(label: &str, danger: bool) -> Choice {
   Choice {
      label: label.to_owned(),
      icon: None,
      danger,
   }
}

fn controls() -> Vec<Choice> {
   if job::busy() {
      let pause = if job::paused() {
         "Resume Purge"
      } else {
         "Pause Purge"
      };
      vec![choice(pause, false), choice("Stop Purge", true)]
   } else {
      vec![
         choice(&format!("{} Messages", Options::verb()), true),
         choice("Count Matches", false),
      ]
   }
}

fn row(label: &str, conditional: bool, children: Vec<Choice>) -> MessageAction {
   MessageAction {
      row: Choice {
         label:  label.to_owned(),
         icon:   Some(Icon::Mana("Trash".to_owned())),
         danger: true,
      },
      priority: 0,
      conditional,
      children,
   }
}

async fn place(target: MenuTarget, id: u64) -> Option<Scope> {
   match target {
      MenuTarget::Guild => {
         Some(Scope::Server {
            server:   id,
            channels: Vec::new(),
         })
      },
      MenuTarget::Channel => Some(Scope::Channel(id)),
      MenuTarget::User => {
         search::dm(id)
            .await
            .map(Scope::Dm)
            .map_err(|why| toast(&format!("Purge: {why}")))
            .ok()
      },
      MenuTarget::Attach => None,
   }
}

async fn press(child: Option<u32>, scope: Option<Scope>) {
   match (job::busy(), child, scope) {
      (true, Some(0), _) => job::toggle_pause(),
      (true, Some(1), _) => job::stop(),
      (false, Some(0), Some(scope)) => job::start(scope).await,
      (false, Some(1), Some(scope)) => job::count(scope).await,
      _ => {},
   }
}

struct PurgeMessages;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_write],
   settings: Options,
   description: "Deletes or edits your own messages in a server, channel, forum or DM from the right-click menu (Desktop)",
   version: "2.0.0",
   author: "Andrew",
   warning: "Deleted messages can't be recovered. Discord may limit or ban accounts that bulk delete.",
)]
impl Plugin for PurgeMessages {
   async fn init() -> Result<(), String> {
      let mut rows = Vec::new();
      for (target, label) in [
         (MenuTarget::Guild, "Purge Messages"),
         (MenuTarget::Channel, "Purge Messages"),
         (MenuTarget::User, "Purge DM Messages"),
      ] {
         for (tag, action) in [
            (MAIN, row(label, false, controls())),
            (QUEUE, row("Add to Purge Queue", true, Vec::new())),
         ] {
            rows.push(add_menu_action(tag, target, &action).map_err(|err| err.name().to_owned())?);
         }
      }
      rows.push(
         add_message_action(HERE, &row("Purge My Messages Here", false, controls()))
            .map_err(|err| err.name().to_owned())?,
      );
      ROWS.set(rows);
      Ok(())
   }

   fn menu_action_visible(tag: u32, _target: MenuTarget, _id: u64) -> bool {
      tag != QUEUE || job::busy()
   }

   fn menu_children(tag: u32, _target: MenuTarget, _id: u64) -> Vec<Choice> {
      if tag == MAIN { controls() } else { Vec::new() }
   }

   async fn menu_action(tag: u32, child: Option<u32>, target: MenuTarget, id: u64) {
      if tag == QUEUE {
         if let Some(scope) = place(target, id).await {
            job::start(scope).await;
         }
         return;
      }
      let scope = if job::busy() {
         None
      } else {
         place(target, id).await
      };
      press(child, scope).await;
   }

   async fn message_action(_tag: u32, child: Option<u32>, message: &Message) {
      let scope = message.channel().map(Scope::Channel);
      press(child, scope).await;
   }
}
