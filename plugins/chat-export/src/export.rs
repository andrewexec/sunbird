use serde_json::value::RawValue;

use crate::{
   Format,
   assets::Assets,
   discord::{
      self,
      Fail,
   },
   filter::Filter,
   format,
   html,
   markdown::Names,
   model::Message,
   name::{
      self,
      Limit,
   },
   sunbird::plugin::{
      host::{
         local_offset,
         sleep,
      },
      storage,
      ui::toast,
   },
   targets::Target,
   time::{
      self,
      Style,
   },
};

const GAP_MS: u32 = 500;
const PROGRESS_EVERY: u64 = 2000;

pub struct Plan {
   pub format:    Format,
   pub media:     bool,
   pub reuse:     bool,
   pub media_dir: String,
   pub markdown:  bool,
   pub after:     u64,
   pub before:    u64,
   pub dates:     (String, String),
   pub filter:    Option<Filter>,
   pub limit:     Limit,
   pub template:  String,
   pub style:     Style,
   pub utc:       bool,
   pub today:     String,
}

#[derive(Default)]
pub struct Tally {
   pub messages: u64,
   pub channels: u64,
   pub skipped:  u64,
   pub failed:   u64,
}

fn save(path: &str, text: &str, append: bool) -> Result<(), Fail> {
   storage::write_file(path, text.as_bytes(), append)
      .map_err(|_| Fail::Other("could not write the file".to_owned()))
}

fn unused(base: &str, extension: &str) -> String {
   let (folder, file) = base.rsplit_once('/').unwrap_or(("", base));
   let there = storage::list_files(folder);
   let mut name = file.to_owned();
   let mut number = 1;
   while there.contains(&format!("{name}.{extension}")) {
      number += 1;
      name = format!("{file} ({number})");
   }
   if folder.is_empty() {
      name
   } else {
      format!("{folder}/{name}")
   }
}

impl Plan {
   const fn extension(&self) -> &'static str {
      match self.format {
         Format::HtmlDark | Format::HtmlLight => "html",
         Format::Json => "json",
         Format::Csv => "csv",
         Format::Text => "txt",
      }
   }

   fn head(&self, target: &Target) -> String {
      let info = &target.info;
      match self.format {
         Format::HtmlDark | Format::HtmlLight => {
            let title = format!("{} - {}", info.guild, info.channel);
            html::head(self.format == Format::HtmlDark, &title, &info.category)
         },
         Format::Json => {
            let guild = serde_json::json!({"id": info.guild_id, "name": info.guild});
            let channel = serde_json::json!({
               "id": info.channel_id,
               "name": info.channel,
               "category": info.category,
            });
            format!("{{\"guild\":{guild},\"channel\":{channel},\"messages\":[")
         },
         Format::Csv => "AuthorID,Author,Date,Content,Attachments,Reactions\r\n".to_owned(),
         Format::Text => format!("Server: {}\nChannel: {}\n\n", info.guild, info.channel),
      }
   }

   fn assets(&self, stem: &str) -> Assets {
      if !self.media {
         return Assets::default();
      }
      let shared = self.media_dir.trim().trim_matches('/');
      if !shared.is_empty() {
         let up = "../".repeat(stem.matches('/').count());
         return Assets::new(shared.to_owned(), format!("{up}{shared}"), self.reuse);
      }
      let (_, file) = stem.rsplit_once('/').unwrap_or(("", stem));
      Assets::new(format!("{stem}_files"), format!("{file}_files"), self.reuse)
   }
}

struct Writer<'a> {
   plan:   &'a Plan,
   target: &'a Target,
   stem:   String,
   part:   u64,
   count:  u64,
   bytes:  u64,
   last:   Option<(String, u64)>,
   chunk:  String,
}

impl Writer<'_> {
   fn path(&self) -> String {
      let extension = self.plan.extension();
      match self.part {
         1 => format!("{}.{extension}", self.stem),
         part => format!("{} [part {part}].{extension}", self.stem),
      }
   }

   fn open(&mut self) -> Result<(), Fail> {
      self.part += 1;
      self.count = 0;
      self.last = None;
      let head = self.plan.head(self.target);
      self.bytes = head.len() as u64;
      save(&self.path(), &head, false)
   }

   fn flush(&mut self) -> Result<(), Fail> {
      let chunk = std::mem::take(&mut self.chunk);
      save(&self.path(), &chunk, true)
   }

   fn close(&mut self) -> Result<(), Fail> {
      if self.plan.format == Format::Json {
         self.chunk.push_str("\n]}\n");
      }
      self.flush()
   }

   fn add(&mut self, raw: &str, message: &Message, assets: &mut Assets) -> Result<(), Fail> {
      let full = match self.plan.limit {
         Limit::None => false,
         Limit::Messages(most) => self.count >= most,
         Limit::Bytes(most) => self.count > 0 && self.bytes >= most,
      };
      if full {
         self.close()?;
         self.open()?;
      }
      let offset = if self.plan.utc {
         0
      } else {
         local_offset(time::of_id(message.number())).unwrap_or_default()
      };
      let names = Names {
         users: &message.mentions,
         roles: &self.target.server.roles,
         channels: &self.target.server.channels,
         style: self.plan.style,
         offset,
      };
      let markdown = self.plan.markdown;
      let text = match self.plan.format {
         Format::HtmlDark | Format::HtmlLight => {
            html::message(message, &names, markdown, assets, &mut self.last)
         },
         Format::Csv => format::csv(message, &names, markdown, assets),
         Format::Text => format::text(message, &names, markdown, assets),
         Format::Json => {
            let comma = if self.count == 0 { "" } else { "," };
            let body = if self.plan.media {
               format::json(raw, message, assets)
            } else {
               raw.to_owned()
            };
            format!("{comma}\n{body}")
         },
      };
      self.count += 1;
      self.bytes += text.len() as u64;
      self.chunk.push_str(&text);
      Ok(())
   }
}

fn page(body: &str) -> Result<Vec<(&str, Message)>, Fail> {
   let unreadable = |_| Fail::Other("unreadable messages".to_owned());
   let mut page = serde_json::from_str::<Vec<&RawValue>>(body)
      .map_err(unreadable)?
      .into_iter()
      .map(|raw| Ok((raw.get(), serde_json::from_str::<Message>(raw.get())?)))
      .collect::<Result<Vec<_>, serde_json::Error>>()
      .map_err(unreadable)?;
   page.sort_unstable_by_key(|(_, message)| message.number());
   Ok(page)
}

pub async fn channel(
   plan: &Plan,
   target: &Target,
   tally: &mut Tally,
   stopped: fn() -> bool,
) -> Result<(), Fail> {
   let channel = target.channel;
   let mut writer = None::<Writer<'_>>;
   let mut assets = Assets::default();
   let mut after = plan.after.saturating_sub(1);
   while !stopped() {
      let body = discord::read(format!(
         "/channels/{channel}/messages?after={after}&limit=100"
      ))
      .await?;
      let page = page(&body)?;
      let Some(newest) = page
         .last()
         .map(|(_, message)| message.number())
         .filter(|&newest| newest > after)
      else {
         break;
      };
      after = newest;
      let writer = match &mut writer {
         Some(writer) => writer,
         empty => {
            let stem = name::path(
               &plan.template,
               &target.info,
               &plan.dates.0,
               &plan.dates.1,
               &plan.today,
            );
            let stem = unused(&stem, plan.extension());
            assets = plan.assets(&stem);
            let mut opened = Writer {
               plan,
               target,
               stem,
               part: 0,
               count: 0,
               bytes: 0,
               last: None,
               chunk: String::new(),
            };
            opened.open()?;
            empty.insert(opened)
         },
      };
      for (raw, message) in page
         .iter()
         .filter(|(_, message)| message.number() < plan.before)
         .filter(|(_, message)| {
            plan
               .filter
               .as_ref()
               .is_none_or(|filter| filter.matches(message))
         })
      {
         writer.add(raw, message, &mut assets)?;
         tally.messages += 1;
         if tally.messages.is_multiple_of(PROGRESS_EVERY) {
            toast(&format!("Exporting: {} messages so far", tally.messages));
         }
      }
      writer.flush()?;
      assets.download().await;
      if newest >= plan.before {
         break;
      }
      sleep(GAP_MS).await;
   }
   if let Some(writer) = &mut writer {
      writer.close()?;
      tally.channels += 1;
   }
   tally.failed += assets.failed;
   Ok(())
}
