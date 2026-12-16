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
   host::{
      current_user,
      sleep,
   },
   json::Value,
   log::{
      Level,
      write,
   },
   types::Icon,
   ui::{
      Action,
      Choice,
      MenuTarget,
      MessageAction,
      add_menu_action,
      current_place,
      toast,
   },
};

const DELETE_GAP_MS: u32 = 1200;
const TRIES: u32 = 8;
const PROGRESS_EVERY: u64 = 50;

#[derive(Clone, Copy)]
struct Scope {
   server:  u64,
   channel: Option<u64>,
}

impl Scope {
   fn search(self, me: u64, before: Option<u64>) -> String {
      let server = self.server;
      let mut path =
         format!("/guilds/{server}/messages/search?include_nsfw=true&author_id={me}");
      if let Some(channel) = self.channel {
         path.push_str(&format!("&channel_id={channel}"));
      }
      path.push_str("&sort_by=timestamp&sort_order=desc");
      if let Some(before) = before {
         path.push_str(&format!("&max_id={before}"));
      }
      path
   }
}

struct Found {
   id:      u64,
   channel: u64,
}

struct Page {
   total: u64,
   oldest: Option<u64>,
   mine:  Vec<Found>,
}

impl Page {
   fn decode(body: &str, me: u64) -> Option<Self> {
      let body = Value::parse(body)?;
      let total = body.get("total_results")?.unsigned()?;
      let mut oldest = None;
      let mut mine = Vec::new();
      for message in body
         .get("messages")?
         .items()
         .iter()
         .flat_map(|group| group.items())
      {
         if message.get("hit").and_then(|hit| hit.boolean()) == Some(false) {
            continue;
         }
         let id = message.get("id")?.unsigned()?;
         let author = message.get("author")?.get("id")?.unsigned()?;
         oldest = Some(oldest.map_or(id, |oldest: u64| oldest.min(id)));
         if author == me {
            mine.push(Found {
               id,
               channel: message.get("channel_id")?.unsigned()?,
            });
         }
      }
      Some(Self {
         total,
         oldest,
         mine,
      })
   }
}

thread_local! {
   static ROWS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
   static BUSY: Cell<bool> = const { Cell::new(false) };
   static STOP: Cell<bool> = const { Cell::new(false) };
}

fn wait_ms(status: u16, body: &str) -> Option<u32> {
   if status != 429 && status != 202 {
      return None;
   }
   let seconds = Value::parse(body)
      .and_then(|body| body.get("retry_after"))
      .and_then(|after| after.number())
      .unwrap_or_default();
   #[expect(
      clippy::cast_possible_truncation,
      clippy::cast_sign_loss,
      reason = "clamped to a minute"
   )]
   Some((seconds.clamp(1.0, 60.0) * 1000.0) as u32)
}

async fn search(scope: Scope, me: u64, before: Option<u64>) -> Result<Page, String> {
   for _ in 0..TRIES {
      let response = get(scope.search(me, before))
         .await
         .map_err(|err| format!("{err:?}"))?;
      if let Some(wait) = wait_ms(response.status, &response.body) {
         sleep(wait).await;
         continue;
      }
      if response.status != 200 {
         return Err(format!("search returned HTTP {}", response.status));
      }
      return Page::decode(&response.body, me).ok_or_else(|| "unreadable search".to_owned());
   }
   Err("Discord kept asking to wait".to_owned())
}

async fn delete(found: &Found) -> Result<bool, String> {
   for _ in 0..TRIES {
      let response = send(Write {
         method: WriteMethod::Delete,
         path:   format!("/channels/{}/messages/{}", found.channel, found.id),
         body:   None,
      })
      .await
      .map_err(|err| format!("{err:?}"))?;
      if let Some(wait) = wait_ms(response.status, &response.body) {
         sleep(wait).await;
         continue;
      }
      return match response.status {
         200..300 | 404 => Ok(true),
         400 | 403 => Ok(false),
         status => Err(format!("delete returned HTTP {status}")),
      };
   }
   Err("Discord kept asking to wait".to_owned())
}

#[derive(Default)]
struct Tally {
   deleted: u64,
   refused: u64,
}

impl Tally {
   fn summary(&self) -> String {
      let refused = match self.refused {
         0 => String::new(),
         refused => format!(", {refused} couldn't be deleted"),
      };
      format!("Deleted {}{refused}", self.deleted)
   }
}

async fn purge(scope: Scope, me: u64, mut page: Page, tally: &mut Tally) -> Result<(), String> {
   loop {
      for found in &page.mine {
         if STOP.get() || current_user() != Some(me) {
            return Ok(());
         }
         if delete(found).await? {
            tally.deleted += 1;
            if tally.deleted.is_multiple_of(PROGRESS_EVERY) {
               toast(&format!("Purging: {}", tally.summary()));
            }
         } else {
            tally.refused += 1;
         }
         sleep(DELETE_GAP_MS).await;
      }
      let Some(oldest) = page.oldest else {
         return Ok(());
      };
      if STOP.get() {
         return Ok(());
      }
      page = search(scope, me, Some(oldest)).await?;
   }
}

async fn run(scope: Scope) {
   let Some(me) = current_user() else {
      toast("Purge: not signed in yet");
      return;
   };
   let page = match search(scope, me, None).await {
      Ok(page) => page,
      Err(why) => {
         toast(&format!("Purge: {why}"));
         return;
      },
   };
   if page.total == 0 {
      toast("Purge: you have no messages there");
      return;
   }
   toast(&format!(
      "Purging {} messages. Pick Stop from the same menu to end it",
      page.total
   ));
   let mut tally = Tally::default();
   let ended = purge(scope, me, page, &mut tally).await;
   let summary = tally.summary();
   toast(&match ended {
      Ok(()) if STOP.get() => format!("Purge stopped. {summary}"),
      Ok(()) => format!("Purge done. {summary}"),
      Err(why) => {
         write(Level::Warn, &format!("purge-messages: {why}"));
         format!("Purge failed: {why}. {summary}")
      },
   });
}

fn choice(running: bool) -> Choice {
   Choice {
      label:  if running {
         "Stop Purge"
      } else {
         "Purge Messages"
      }
      .to_owned(),
      icon:   None,
      danger: !running,
   }
}

fn row(target: MenuTarget) -> Result<Action, String> {
   add_menu_action(0, target, &MessageAction {
      row:         Choice {
         label:  "Purge Messages".to_owned(),
         icon:   Some(Icon::Mana("Trash".to_owned())),
         danger: true,
      },
      priority:    0,
      conditional: false,
      children:    vec![choice(false)],
   })
   .map_err(|err| err.name().to_owned())
}

struct PurgeMessages;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_write],
   description: "Deletes your own messages in a server or channel from its right-click menu (Desktop)",
   version: "1.0.0",
   author: "Andrew",
   warning: "Deleted messages can't be recovered. Discord may limit or ban accounts that bulk delete.",
)]
impl Plugin for PurgeMessages {
   async fn init() -> Result<(), String> {
      ROWS.set(vec![row(MenuTarget::Guild)?, row(MenuTarget::Channel)?]);
      Ok(())
   }

   fn menu_children(_tag: u32, _target: MenuTarget, _id: u64) -> Vec<Choice> {
      vec![choice(BUSY.get())]
   }

   async fn menu_action(_tag: u32, child: Option<u32>, target: MenuTarget, id: u64) {
      if child != Some(0) {
         return;
      }
      if BUSY.get() {
         STOP.set(true);
         toast("Stopping the purge");
         return;
      }
      let scope = match target {
         MenuTarget::Guild => {
            Scope {
               server:  id,
               channel: None,
            }
         },
         MenuTarget::Channel => {
            let Some(server) = current_place().guild else {
               toast("Purge: open the server first");
               return;
            };
            Scope {
               server,
               channel: Some(id),
            }
         },
         MenuTarget::User => return,
      };
      BUSY.set(true);
      STOP.set(false);
      run(scope).await;
      BUSY.set(false);
   }
}
