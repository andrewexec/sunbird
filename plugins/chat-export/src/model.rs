use serde::{
   Deserialize,
   Deserializer,
};

fn nullable<'de, D: Deserializer<'de>, T: Default + Deserialize<'de>>(
   from: D,
) -> Result<T, D::Error> {
   Option::<T>::deserialize(from).map(Option::unwrap_or_default)
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct User {
   pub id:            String,
   pub username:      String,
   pub global_name:   Option<String>,
   pub discriminator: Option<String>,
   pub avatar:        Option<String>,
}

impl User {
   pub fn name(&self) -> &str {
      self.global_name.as_deref().unwrap_or(&self.username)
   }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Attachment {
   pub id:           String,
   pub filename:     String,
   pub url:          String,
   pub content_type: Option<String>,
   pub size:         u64,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Media {
   pub url:       Option<String>,
   pub proxy_url: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Named {
   pub name: Option<String>,
   pub text: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Field {
   pub name:  String,
   pub value: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Embed {
   pub title:       Option<String>,
   pub description: Option<String>,
   pub url:         Option<String>,
   pub color:       Option<u32>,
   pub author:      Option<Named>,
   pub footer:      Option<Named>,
   #[serde(deserialize_with = "nullable")]
   pub fields:      Vec<Field>,
   pub image:       Option<Media>,
   pub thumbnail:   Option<Media>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Emoji {
   pub id:       Option<String>,
   pub name:     Option<String>,
   pub animated: Option<bool>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Reaction {
   pub count: u64,
   pub emoji: Emoji,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Sticker {
   pub id:          String,
   pub name:        String,
   pub format_type: u8,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Message {
   pub id:                 String,
   #[serde(rename = "type")]
   pub kind:               u8,
   #[serde(deserialize_with = "nullable")]
   pub content:            String,
   pub author:             User,
   #[serde(deserialize_with = "nullable")]
   pub attachments:        Vec<Attachment>,
   #[serde(deserialize_with = "nullable")]
   pub embeds:             Vec<Embed>,
   #[serde(deserialize_with = "nullable")]
   pub reactions:          Vec<Reaction>,
   #[serde(deserialize_with = "nullable")]
   pub mentions:           Vec<User>,
   #[serde(deserialize_with = "nullable")]
   pub sticker_items:      Vec<Sticker>,
   pub referenced_message: Option<Box<Message>>,
   pub edited_timestamp:   Option<String>,
   #[serde(deserialize_with = "nullable")]
   pub pinned:             bool,
}

impl Message {
   pub fn number(&self) -> u64 {
      self.id.parse().unwrap_or_default()
   }

   pub const fn event(&self) -> Option<&'static str> {
      Some(match self.kind {
         1 => "added someone to the group",
         2 => "removed someone from the group",
         3 => "started a call",
         4 => "changed the channel name",
         5 => "changed the channel icon",
         6 => "pinned a message",
         7 => "joined the server",
         8..=11 => "boosted the server",
         12 => "followed an announcement channel",
         18 => "started a thread",
         _ => return None,
      })
   }
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Channel {
   pub id:         String,
   #[serde(rename = "type")]
   pub kind:       u8,
   pub name:       Option<String>,
   pub guild_id:   Option<String>,
   pub parent_id:  Option<String>,
   pub position:   Option<i64>,
   #[serde(deserialize_with = "nullable")]
   pub recipients: Vec<User>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Role {
   pub id:   String,
   pub name: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Guild {
   pub id:    String,
   pub name:  String,
   #[serde(deserialize_with = "nullable")]
   pub roles: Vec<Role>,
}
