mod assets;
mod discord;
mod export;
mod filter;
mod format;
mod html;
mod markdown;
mod model;
mod name;
mod targets;
mod time;

use std::cell::{
   Cell,
   RefCell,
};

use export::{
   Plan,
   Tally,
};
use targets::Job;

use sunbird::plugin::{
   entities::Message,
   host::{
      local_offset,
      now,
   },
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
enum Format {
   #[choice(value = "html", label = "HTML (dark)")]
   HtmlDark,
   #[choice(value = "html-light", label = "HTML (light)")]
   HtmlLight,
   #[choice(value = "json", label = "JSON")]
   Json,
   #[choice(value = "csv", label = "CSV")]
   Csv,
   #[choice(value = "txt", label = "Plain text")]
   Text,
}

#[derive(sunbird_sdk::Choice, Clone, Copy, PartialEq, Eq)]
enum Threads {
   #[choice(value = "none", label = "None")]
   None,
   #[choice(value = "active", label = "Active only")]
   Active,
   #[choice(value = "all", label = "Active and archived")]
   All,
}

#[derive(sunbird_sdk::Choice, Clone, Copy, PartialEq, Eq)]
enum Dates {
   #[choice(value = "iso", label = "2026-01-31 18:30")]
   Iso,
   #[choice(value = "dmy", label = "31/01/2026 18:30")]
   DayFirst,
   #[choice(value = "mdy", label = "01/31/2026 6:30 PM")]
   MonthFirst,
}

#[derive(sunbird_sdk::Settings)]
struct Options {
   #[setting(
      key = "format",
      title = "Format",
      description = "What the export is written as",
      default = Format::HtmlDark
   )]
   format:    Format,
   #[setting(
      key = "after",
      title = "After",
      description = "Only messages from this date on: YYYY-MM-DD, with an optional HH:MM",
      default = ""
   )]
   after:     String,
   #[setting(
      key = "before",
      title = "Before",
      description = "Only messages before this date: YYYY-MM-DD, with an optional HH:MM",
      default = ""
   )]
   before:    String,
   #[setting(
      key = "filter",
      title = "Message filter",
      description = "from:name mentions:name has:image words \"a phrase\", with | for or, - for \
                     not, and brackets",
      default = ""
   )]
   filter:    String,
   #[setting(
      key = "partition",
      title = "Split into parts",
      description = "A message count like 1000 or a size like 20mb. Empty keeps one file",
      default = ""
   )]
   partition: String,
   #[setting(
      key = "path",
      title = "File name",
      description = "%G server, %C channel, %T category, %g %c %t their ids, %p %P positions, %a \
                     %b dates, %d today. / makes a folder",
      default = "%G/%C [%c]"
   )]
   path:      String,
   #[setting(
      key = "threads",
      title = "Include threads",
      description = "When exporting a channel or a server",
      default = Threads::None
   )]
   threads:   Threads,
   #[setting(
      key = "voice",
      title = "Include voice channels",
      description = "Their text chat, when exporting a server",
      default = true
   )]
   voice:     bool,
   #[setting(
      key = "markdown",
      title = "Format markdown",
      description = "Draws formatting and writes mentions and emoji as names",
      default = true
   )]
   markdown:  bool,
   #[setting(
      key = "media",
      title = "Download assets",
      description = "Saves attachments, avatars, emoji and pictures, which takes longer",
      default = false
   )]
   media:     bool,
   #[setting(
      key = "reuse",
      title = "Reuse assets",
      description = "Skips files an earlier export already saved in the same folder",
      default = true
   )]
   reuse:     bool,
   #[setting(
      key = "mediaDir",
      title = "Assets folder",
      description = "One folder shared by every export. Empty puts one beside each file",
      default = ""
   )]
   media_dir: String,
   #[setting(
      key = "dates",
      title = "Date format",
      description = "In HTML, CSV and text",
      default = Dates::Iso
   )]
   dates:     Dates,
   #[setting(
      key = "utc",
      title = "Use UTC",
      description = "Instead of this computer's time zone",
      default = false
   )]
   utc:       bool,
}

impl Options {
   fn plan(self) -> Result<Plan, String> {
      let utc = self.utc;
      let offset = |ms| {
         if utc {
            0
         } else {
            local_offset(ms).unwrap_or_default()
         }
      };
      let bound = |text: &str, empty: u64| {
         if text.trim().is_empty() {
            return Ok(empty);
         }
         let ms = time::parse(text)
            .ok_or_else(|| format!("\"{}\" is not a date like 2026-01-31", text.trim()))?;
         let shift = i64::from(offset(ms)) * 1000;
         Ok::<_, String>(time::snowflake(ms.saturating_add_signed(-shift)))
      };
      let now = now();
      let today = time::format(now, offset(now), time::Style::Iso);
      Ok(Plan {
         format: self.format,
         media: self.media,
         reuse: self.reuse,
         markdown: self.markdown,
         after: bound(&self.after, 0)?,
         before: bound(&self.before, u64::MAX)?,
         filter: filter::parse(&self.filter)?,
         limit: name::Limit::parse(&self.partition)
            .ok_or("Split into parts takes a number like 1000 or a size like 20mb")?,
         style: match self.dates {
            Dates::Iso => time::Style::Iso,
            Dates::DayFirst => time::Style::DayFirst,
            Dates::MonthFirst => time::Style::MonthFirst,
         },
         utc,
         today: today.chars().take(10).collect(),
         dates: (self.after, self.before),
         template: self.path,
         media_dir: self.media_dir,
      })
   }
}

thread_local! {
   static ROWS: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
   static BUSY: Cell<bool> = const { Cell::new(false) };
   static STOP: Cell<bool> = const { Cell::new(false) };
}

fn stopped() -> bool {
   STOP.get()
}

async fn run(job: Job, tally: &mut Tally) -> Result<(), String> {
   let options = Options::load();
   let (threads, voice) = (options.threads, options.voice);
   let plan = options.plan()?;
   let single = matches!(job, Job::Channel { .. });
   for job in targets::split(job).await.map_err(discord::Fail::why)? {
      if stopped() {
         break;
      }
      let targets = match targets::list(job, threads, voice).await {
         Ok(targets) => targets,
         Err(discord::Fail::Hidden) if !single => {
            tally.skipped += 1;
            continue;
         },
         Err(err) => return Err(err.why()),
      };
      let only = single && targets.len() == 1;
      for target in &targets {
         if stopped() {
            break;
         }
         match export::channel(&plan, target, tally, stopped).await {
            Ok(()) => {},
            Err(discord::Fail::Hidden) if !only => tally.skipped += 1,
            Err(err) => return Err(err.why()),
         }
      }
   }
   Ok(())
}

async fn start(job: Job) {
   if BUSY.replace(true) {
      toast("An export is already running");
      return;
   }
   STOP.set(false);
   toast("Exporting");
   let mut tally = Tally::default();
   let ended = run(job, &mut tally).await;
   let mut summary = format!(
      "{} messages from {} chats to files/chat-export",
      tally.messages, tally.channels
   );
   if tally.skipped > 0 {
      summary.push_str(&format!(", {} you can't read skipped", tally.skipped));
   }
   if tally.failed > 0 {
      summary.push_str(&format!(", {} files failed", tally.failed));
   }
   toast(&match ended {
      Ok(()) if stopped() => format!("Export stopped. Saved {summary}"),
      Ok(()) => format!("Saved {summary}"),
      Err(why) => format!("Export failed: {why}. Saved {summary}"),
   });
   BUSY.set(false);
}

fn row(label: &str, children: &[&str]) -> MessageAction {
   MessageAction {
      row:         Choice {
         label:  label.to_owned(),
         icon:   Some(Icon::Mana("Download".to_owned())),
         danger: false,
      },
      priority:    0,
      conditional: false,
      children:    children
         .iter()
         .map(|&label| {
            Choice {
               label:  label.to_owned(),
               icon:   None,
               danger: false,
            }
         })
         .collect(),
   }
}

struct ChatExport;

#[sunbird_sdk::plugin(
   platform: "desktop",
   grants: [discord_read, http],
   settings: Options,
   description: "Exports chats, forums, servers and DMs as HTML, JSON, CSV or text (Desktop)",
   version: "2.0.0",
   author: "Andrew",
   warning: "Exporting many chats sends many requests, which Discord may treat as automation and \
             limit or ban the account.",
)]
impl Plugin for ChatExport {
   async fn init() -> Result<(), String> {
      let chat = row("Export Chat", &["Start Export", "Stop Export"]);
      let mut rows = vec![add_message_action(0, &chat).map_err(|err| err.name().to_owned())?];
      for (target, row) in [
         (MenuTarget::Channel, chat),
         (
            MenuTarget::User,
            row(
               "Export DM",
               &["Start Export", "Stop Export", "Export All DMs"],
            ),
         ),
         (
            MenuTarget::Guild,
            row(
               "Export Server",
               &["Start Export", "Stop Export", "Export Everything"],
            ),
         ),
      ] {
         rows.push(add_menu_action(0, target, &row).map_err(|err| err.name().to_owned())?);
      }
      ROWS.set(rows);
      Ok(())
   }

   async fn menu_action(_tag: u32, child: Option<u32>, target: MenuTarget, id: u64) {
      let job = match (child, target) {
         (Some(1), _) => return STOP.set(true),
         (Some(0), MenuTarget::Guild) => Job::Server(id),
         (Some(2), MenuTarget::Guild) => Job::Everything,
         (Some(2), MenuTarget::User) => Job::Dms,
         (Some(0), MenuTarget::User) => {
            match discord::dm(id).await {
               Ok(id) => Job::Channel { id, listed: false },
               Err(why) => return toast(&format!("Export failed: {}", why.why())),
            }
         },
         (Some(0), _) => Job::Channel { id, listed: true },
         _ => return,
      };
      start(job).await;
   }

   async fn message_action(_tag: u32, child: Option<u32>, message: &Message) {
      match (child, message.channel()) {
         (Some(1), _) => STOP.set(true),
         (Some(0), Some(id)) => start(Job::Channel { id, listed: false }).await,
         _ => {},
      }
   }
}
