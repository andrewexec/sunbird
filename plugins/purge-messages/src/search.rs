use crate::sunbird::plugin::{
   discord::get,
   discord_write::{
      Write,
      WriteMethod,
      send,
   },
   host::sleep,
   json::Value,
};

use crate::options::{
   Act,
   Filter,
};

const TRIES: u32 = 8;

const POSTS: usize = 100;

pub enum Scope {
   Server { server: u64, channels: Vec<u64> },
   Dm(u64),
   Channel(u64),
}

fn encoded(text: &str) -> String {
   text
      .bytes()
      .map(|byte| {
         if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            char::from(byte).to_string()
         } else {
            format!("%{byte:02X}")
         }
      })
      .collect()
}

impl Scope {
   fn search(&self, me: u64, filter: &Filter, before: Option<u64>) -> String {
      let mut path = match self {
         Self::Server { server, channels } => {
            let channels = channels
               .iter()
               .map(|channel| format!("&channel_id={channel}"))
               .collect::<String>();
            format!("/guilds/{server}/messages/search?include_nsfw=true&author_id={me}{channels}")
         },
         Self::Dm(channel) | Self::Channel(channel) => format!("/channels/{channel}/messages/search?author_id={me}"),
      };
      if !filter.contains.is_empty() {
         path.push_str(&format!("&content={}", encoded(&filter.contains)));
      }
      if let Some(has) = filter.has {
         path.push_str(&format!("&has={has}"));
      }
      if filter.keep_pinned {
         path.push_str("&pinned=false");
      }
      if let Some(min) = filter.min_id {
         path.push_str(&format!("&min_id={min}"));
      }
      path.push_str("&sort_by=timestamp&sort_order=desc");
      if let Some(max) = before.or(filter.max_id) {
         path.push_str(&format!("&max_id={max}"));
      }
      path
   }
}

pub struct Found {
   pub id:      u64,
   pub channel: u64,
   files:       bool,
   links:       bool,
   text:        String,
}

impl Found {
   pub fn wanted(&self, filter: &Filter) -> bool {
      if filter.keep_files && (self.files || self.links) {
         return false;
      }
      match &filter.act {
         Act::Delete => true,
         Act::Strip => self.files,
         Act::Replace(text) => self.text != *text,
      }
   }
}

pub struct Page {
   pub total:  u64,
   pub oldest: Option<u64>,
   pub mine:   Vec<Found>,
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
         if author != me {
            continue;
         }
         let text = message
            .get("content")
            .and_then(|content| content.text())
            .unwrap_or_default();
         mine.push(Found {
            id,
            channel: message.get("channel_id")?.unsigned()?,
            files: message
               .get("attachments")
               .is_some_and(|files| !files.items().is_empty()),
            links: text.contains("http://") || text.contains("https://"),
            text,
         });
      }
      Some(Self {
         total,
         oldest,
         mine,
      })
   }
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

async fn read(path: String) -> Result<String, String> {
   for _ in 0..TRIES {
      let response = get(path.clone())
         .await
         .map_err(|err| format!("{err:?}"))?;
      if let Some(wait) = wait_ms(response.status, &response.body) {
         sleep(wait).await;
         continue;
      }
      if response.status != 200 {
         return Err(format!("Discord returned HTTP {}", response.status));
      }
      return Ok(response.body);
   }
   Err("Discord kept asking to wait".to_owned())
}

pub async fn search(
   scope: &Scope,
   me: u64,
   filter: &Filter,
   before: Option<u64>,
) -> Result<Page, String> {
   let body = read(scope.search(me, filter, before)).await?;
   Page::decode(&body, me).ok_or_else(|| "unreadable search".to_owned())
}

pub async fn dm(user: u64) -> Result<u64, String> {
   let body = read("/users/@me/channels".to_owned()).await?;
   Value::parse(&body)
      .ok_or("unreadable DMs")?
      .items()
      .into_iter()
      .find(|channel| {
         channel.get("type").and_then(|kind| kind.unsigned()) == Some(1)
            && channel.get("recipients").is_some_and(|people| {
               people
                  .items()
                  .iter()
                  .any(|person| person.get("id").and_then(|id| id.unsigned()) == Some(user))
            })
      })
      .and_then(|channel| channel.get("id")?.unsigned())
      .ok_or_else(|| "you have no open DM with them".to_owned())
}

async fn posts(forum: u64) -> Result<Vec<u64>, String> {
   let mut posts = Vec::<u64>::new();
   loop {
      let before = posts.iter().min().copied();
      let max = before
         .map(|id| format!("&max_id={id}"))
         .unwrap_or_default();
      let body = read(format!(
         "/channels/{forum}/threads/search?sort_by=creation_time&sort_order=desc&limit=25{max}"
      ))
      .await?;
      let body = Value::parse(&body).ok_or("unreadable posts")?;
      let known = posts.len();
      posts.extend(
         body
            .get("threads")
            .ok_or("unreadable posts")?
            .items()
            .iter()
            .filter_map(|thread| thread.get("id")?.unsigned())
            .filter(|&id| before.is_none_or(|before| id < before)),
      );
      if posts.len() == known || body.get("has_more").and_then(|more| more.boolean()) != Some(true) {
         return Ok(posts);
      }
   }
}

pub async fn expand(scope: Scope) -> Result<Vec<Scope>, String> {
   let Scope::Channel(channel) = scope else {
      return Ok(vec![scope]);
   };
   let body = read(format!("/channels/{channel}")).await?;
   let body = Value::parse(&body).ok_or("unreadable channel")?;
   let kind = body
      .get("type")
      .and_then(|kind| kind.unsigned())
      .ok_or("unreadable channel")?;
   let Some(server) = body.get("guild_id").and_then(|id| id.unsigned()) else {
      return Ok(vec![Scope::Dm(channel)]);
   };
   let within = |channels: Vec<u64>| Scope::Server { server, channels };
   if !matches!(kind, 15 | 16) {
      return Ok(vec![within(vec![channel])]);
   }
   Ok(posts(channel)
      .await?
      .chunks(POSTS)
      .map(|posts| within(posts.to_vec()))
      .collect())
}

pub async fn change(found: &Found, act: &Act) -> Result<bool, String> {
   let path = format!("/channels/{}/messages/{}", found.channel, found.id);
   let (method, body) = match act {
      Act::Delete => (WriteMethod::Delete, None),
      Act::Strip => (WriteMethod::Patch, Some(r#"{"attachments":[]}"#.to_owned())),
      Act::Replace(text) => {
         let text = Value::parse("{}").and_then(|body| {
            body.set("content", &quoted(text)).then(|| body.to_text())
         });
         (WriteMethod::Patch, text)
      },
   };
   for _ in 0..TRIES {
      let response = send(Write {
         method,
         path: path.clone(),
         body: body.clone(),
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
         status => Err(format!("Discord returned HTTP {status}")),
      };
   }
   Err("Discord kept asking to wait".to_owned())
}

fn quoted(text: &str) -> String {
   let mut out = String::from("\"");
   for c in text.chars() {
      match c {
         '"' => out.push_str("\\\""),
         '\\' => out.push_str("\\\\"),
         '\n' => out.push_str("\\n"),
         c if c < ' ' => out.push_str(&format!("\\u{:04x}", u32::from(c))),
         c => out.push(c),
      }
   }
   out.push('"');
   out
}
