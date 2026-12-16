use serde::{
   Deserialize,
   de::DeserializeOwned,
};

use crate::{
   model::{
      Channel,
      Guild,
   },
   sunbird::plugin::{
      discord::get,
      host::sleep,
      json::Value,
   },
};

const TRIES: u32 = 8;

pub enum Fail {
   Hidden,
   Other(String),
}

impl Fail {
   pub fn why(self) -> String {
      match self {
         Self::Hidden => "you can't read it".to_owned(),
         Self::Other(why) => why,
      }
   }
}

pub async fn read(path: String) -> Result<String, Fail> {
   for _ in 0..TRIES {
      let response = get(path.clone())
         .await
         .map_err(|err| Fail::Other(format!("{err:?}")))?;
      if response.status == 429 || response.status == 202 {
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
         200 => Ok(response.body),
         403 | 404 => Err(Fail::Hidden),
         status => Err(Fail::Other(format!("Discord returned HTTP {status}"))),
      };
   }
   Err(Fail::Other("Discord kept asking to wait".to_owned()))
}

async fn decode<T: DeserializeOwned>(path: String) -> Result<T, Fail> {
   let body = read(path).await?;
   serde_json::from_str(&body).map_err(|err| Fail::Other(format!("unreadable reply: {err}")))
}

pub async fn channel(id: u64) -> Result<Channel, Fail> {
   decode(format!("/channels/{id}")).await
}

pub async fn guild(id: &str) -> Result<Guild, Fail> {
   decode(format!("/guilds/{id}")).await
}

pub async fn guild_channels(id: &str) -> Result<Vec<Channel>, Fail> {
   decode(format!("/guilds/{id}/channels")).await
}

pub async fn dms() -> Result<Vec<Channel>, Fail> {
   decode("/users/@me/channels".to_owned()).await
}

pub async fn guilds() -> Result<Vec<Guild>, Fail> {
   let mut all = Vec::<Guild>::new();
   loop {
      let after = all.last().map_or("0", |guild| &guild.id);
      let page = decode::<Vec<Guild>>(format!("/users/@me/guilds?limit=200&after={after}")).await?;
      let full = page.len() == 200;
      all.extend(page);
      if !full {
         return Ok(all);
      }
   }
}

#[derive(Deserialize)]
struct Threads {
   threads:  Vec<Channel>,
   #[serde(default)]
   has_more: bool,
}

pub async fn threads(channel: &str, active: bool) -> Result<Vec<Channel>, Fail> {
   let archived = if active { "&archived=false" } else { "" };
   let mut all = Vec::<Channel>::new();
   loop {
      let before = all
         .iter()
         .filter_map(|thread| thread.id.parse::<u64>().ok())
         .min();
      let max = before
         .map(|id| format!("&max_id={id}"))
         .unwrap_or_default();
      let page = decode::<Threads>(format!(
         "/channels/{channel}/threads/search?sort_by=creation_time&sort_order=desc&limit=25\
          {archived}{max}"
      ))
      .await?;
      let known = all.len();
      all.extend(page.threads.into_iter().filter(|thread| {
         before.is_none_or(|before| thread.id.parse::<u64>().is_ok_and(|id| id < before))
      }));
      if all.len() == known || !page.has_more {
         return Ok(all);
      }
   }
}

pub async fn dm(user: u64) -> Result<u64, Fail> {
   let user = user.to_string();
   dms()
      .await?
      .into_iter()
      .find(|channel| channel.kind == 1 && channel.recipients.iter().any(|one| one.id == user))
      .and_then(|channel| channel.id.parse().ok())
      .ok_or_else(|| Fail::Other("you have no open DM with them".to_owned()))
}
