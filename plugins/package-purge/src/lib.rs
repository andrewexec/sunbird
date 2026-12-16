use std::cell::{
   Cell,
   RefCell,
};

use sunbird::plugin::{
   commands::{
      Branch,
      Command,
      CommandShape,
      Invocation,
      Outcome,
      Subcommand,
      declare_command,
   },
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::{
      defer,
      sleep,
   },
   json::Value,
   storage,
   types::Place,
   ui::toast,
};

const ROOT: &str = "messages";
const DONE: &str = "done";
const GAP_MS: u32 = 1200;
const TRIES: u32 = 8;

thread_local! {
   static COMMAND: RefCell<Option<Command>> = const { RefCell::new(None) };
   static BUSY: Cell<bool> = const { Cell::new(false) };
   static STOP: Cell<bool> = const { Cell::new(false) };
}

fn folders() -> Vec<String> {
   storage::list_files(ROOT)
      .into_iter()
      .filter(|name| name.ends_with('/'))
      .collect()
}

fn json(path: &str) -> Option<Value> {
   Value::parse(&String::from_utf8(storage::read_file(path)?).ok()?)
}

fn listed(folder: &str) -> Option<(u64, Vec<u64>)> {
   let channel = json(&format!("{ROOT}/{folder}channel.json"))?
      .get("id")?
      .unsigned()?;
   let ids = json(&format!("{ROOT}/{folder}messages.json"))?
      .items()
      .iter()
      .filter_map(|message| message.get("ID")?.unsigned())
      .collect();
   Some((channel, ids))
}

fn done() -> Vec<String> {
   storage::get(DONE)
      .and_then(|raw| Value::parse(&raw))
      .map(|list| list.items().iter().filter_map(|item| item.text()).collect())
      .unwrap_or_default()
}

fn remember(done: &[String]) {
   let quoted = done.iter().map(|name| format!("\"{name}\""));
   let _ = storage::set(DONE, &format!("[{}]", quoted.collect::<Vec<_>>().join(",")));
}

async fn delete(channel: u64, id: u64) -> Result<bool, String> {
   for _ in 0..TRIES {
      let response = send(Write {
         method: WriteMethod::Delete,
         path:   format!("/channels/{channel}/messages/{id}"),
         body:   None,
      })
      .await
      .map_err(|err| format!("{err:?}"))?;
      if response.status == 429 {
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
         continue;
      }
      return match response.status {
         200..300 | 404 => Ok(true),
         400 | 403 => Ok(false),
         status => Err(format!("Discord returned HTTP {status}")),
      };
   }
   Err("Discord kept asking to wait".to_owned())
}

async fn run() -> Result<(u64, u64), String> {
   let mut finished = done();
   let (mut deleted, mut refused) = (0_u64, 0);
   for folder in folders() {
      if finished.contains(&folder) {
         continue;
      }
      let Some((channel, ids)) = listed(&folder) else {
         continue;
      };
      for id in ids {
         if STOP.get() {
            return Ok((deleted, refused));
         }
         if delete(channel, id).await? {
            deleted += 1;
            if deleted.is_multiple_of(50) {
               toast(&format!("Package purge: {deleted} deleted"));
            }
         } else {
            refused += 1;
         }
         sleep(GAP_MS).await;
      }
      finished.push(folder);
      remember(&finished);
   }
   Ok((deleted, refused))
}

fn count() -> String {
   let finished = done();
   let (mut channels, mut messages) = (0, 0);
   for folder in folders() {
      if !finished.contains(&folder)
         && let Some((_, ids)) = listed(&folder)
      {
         channels += 1;
         messages += ids.len();
      }
   }
   if channels == 0 {
      return "Nothing to delete. Put the package's messages folder in files/package-purge"
         .to_owned();
   }
   format!("{messages} messages in {channels} channels")
}

struct PackagePurge;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_write],
   description: "Deletes the messages listed in your Discord data package with /package-purge (Desktop)",
   version: "1.0.0",
   author: "Andrew",
   warning: "Deletes every message your data package lists. Deleted messages can't be recovered.",
)]
impl Plugin for PackagePurge {
   async fn init() -> Result<(), String> {
      let leaf = |name: &str, description: &str| {
         Branch::Subcommand(Subcommand {
            name:        name.to_owned(),
            description: description.to_owned(),
            options:     Vec::new(),
         })
      };
      let command = declare_command(
         0,
         "package-purge",
         "Deletes the messages your data package lists",
         None,
         &CommandShape::Subcommands(vec![
            leaf("count", "Says how much is left, changing nothing"),
            leaf("start", "Deletes every message the package lists"),
            leaf("stop", "Stops deleting"),
         ]),
      )
      .map_err(|_| "/package-purge is unavailable".to_owned())?;
      COMMAND.set(Some(command));
      Ok(())
   }

   async fn invoked(_tag: u32, invocation: Invocation, _place: Place) -> Outcome {
      match invocation.path.first().map(String::as_str) {
         Some("count") => Outcome::Reply(count()),
         Some("stop") => {
            STOP.set(true);
            Outcome::Reply("Stopping".to_owned())
         },
         Some("start") if folders().is_empty() => Outcome::Reply(count()),
         Some("start") if !BUSY.replace(true) => {
            STOP.set(false);
            defer(0, 0);
            Outcome::Reply("Deleting. /package-purge stop ends it".to_owned())
         },
         _ => Outcome::Reply("Already running".to_owned()),
      }
   }

   async fn deferred(_tag: u32, _id: u64) {
      toast(&match run().await {
         Ok((deleted, refused)) => {
            format!("Package purge ended. Deleted {deleted}, Discord refused {refused}")
         },
         Err(why) => format!("Package purge failed: {why}"),
      });
      BUSY.set(false);
   }
}
