mod stats;

use std::cell::RefCell;

use stats::Stats;
use sunbird::plugin::{
   discord::get,
   entities::Message,
   json::Value,
   types::Icon,
   ui::{
      Action,
      Align,
      Choice,
      Component,
      MenuTarget,
      MessageAction,
      Mounted,
      Node,
      Space,
      Stack,
      Text,
      TextStyle,
      add_menu_action,
      add_message_action,
      open_page,
      toast,
   },
};

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "limit",
      title = "Messages to read",
      description = "Newest first, at most 10000",
      default = 1000.0
   )]
   limit: f64,
   #[setting(
      key = "find",
      title = "Find text",
      description = "The report lists the newest messages holding this",
      default = ""
   )]
   find:  String,
}

#[derive(Default)]
struct Held {
   channel: Option<Action>,
   message: Option<Action>,
   page:    Option<Mounted>,
}

thread_local! {
   static HELD: RefCell<Held> = RefCell::new(Held::default());
}

async fn read(channel: u64) -> Result<Stats, String> {
   let options = Options::load();
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped"
   )]
   let mut left = options.limit.clamp(1.0, 10_000.0) as usize;
   let mut stats = Stats::new(options.find.trim().to_lowercase());
   let mut before = None::<u64>;
   while left > 0 {
      let cursor = before.map_or_else(String::new, |id| format!("&before={id}"));
      let response = get(format!("/channels/{channel}/messages?limit=100{cursor}"))
         .await
         .map_err(|err| format!("{err:?}"))?;
      if response.status != 200 {
         return Err(format!("Discord returned HTTP {}", response.status));
      }
      let messages = Value::parse(&response.body)
         .ok_or("unreadable messages")?
         .items();
      let Some(oldest) = messages
         .iter()
         .filter_map(|message| message.get("id")?.unsigned())
         .min()
      else {
         break;
      };
      before = Some(oldest);
      for message in messages.iter().take(left) {
         stats.add(message);
      }
      left = left.saturating_sub(messages.len());
   }
   Ok(stats)
}

fn show(rows: &[(String, Vec<String>)]) -> Option<Mounted> {
   let root = Node::create(
      0,
      &Component::Column(Stack {
         gap:   Space::Sm,
         align: Align::Stretch,
         wrap:  false,
      }),
   )
   .ok()?;
   let text = |value: &str, style| {
      Node::create(
         0,
         &Component::Text(Text {
            value: value.to_owned(),
            style,
            color: None,
         }),
      )
      .ok()
   };
   for (title, lines) in rows {
      root.insert(&text(title, TextStyle::Heading)?, None);
      for line in lines {
         root.insert(&text(line, TextStyle::Body)?, None);
      }
   }
   open_page("Channel Report", &root).ok()
}

async fn report(channel: u64) {
   toast("Reading messages");
   match read(channel).await {
      Ok(stats) => {
         let page = show(&stats.sections());
         HELD.with_borrow_mut(|held| held.page = page);
      },
      Err(why) => toast(&format!("Channel Report: {why}")),
   }
}

struct ChannelReport;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_read],
   settings: Options,
   description: "Shows who posts, what gets reacted to and where links go in a channel (Desktop)",
   version: "1.0.0",
   author: "Andrew",
)]
impl Plugin for ChannelReport {
   async fn init() -> Result<(), String> {
      let row = MessageAction {
         row:         Choice {
            label:  "Channel Report".to_owned(),
            icon:   Some(Icon::Mana("List".to_owned())),
            danger: false,
         },
         priority:    0,
         conditional: false,
         children:    Vec::new(),
      };
      let channel = add_menu_action(0, MenuTarget::Channel, &row)
         .map_err(|err| err.name().to_owned())?;
      let message = add_message_action(0, &row).map_err(|err| err.name().to_owned())?;
      HELD.with_borrow_mut(|held| {
         held.channel = Some(channel);
         held.message = Some(message);
      });
      Ok(())
   }

   async fn menu_action(_tag: u32, _child: Option<u32>, _target: MenuTarget, id: u64) {
      report(id).await;
   }

   async fn message_action(_tag: u32, _child: Option<u32>, message: &Message) {
      if let Some(channel) = message.channel() {
         report(channel).await;
      }
   }
}
