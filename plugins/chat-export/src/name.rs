#[derive(Default)]
pub struct Info {
   pub guild_id:          String,
   pub guild:             String,
   pub category_id:       String,
   pub category:          String,
   pub channel_id:        String,
   pub channel:           String,
   pub position:          i64,
   pub category_position: i64,
}

#[derive(Clone, Copy)]
pub enum Limit {
   None,
   Messages(u64),
   Bytes(u64),
}

impl Limit {
   pub fn parse(text: &str) -> Option<Self> {
      let text = text.trim().to_lowercase();
      if text.is_empty() {
         return Some(Self::None);
      }
      let sized = [("kb", 1u64 << 10), ("mb", 1 << 20), ("gb", 1 << 30)]
         .into_iter()
         .find_map(|(unit, size)| Some((text.strip_suffix(unit)?, size)));
      let (number, size) = sized.unwrap_or((&text, 0));
      let number = number.trim().parse::<u64>().ok().filter(|&n| n > 0)?;
      Some(match size {
         0 => Self::Messages(number),
         size => Self::Bytes(number.saturating_mul(size)),
      })
   }
}

fn part(text: &str) -> String {
   let text = text
      .chars()
      .map(|c| {
         if c.is_control() || "\\/:*?\"<>|".contains(c) {
            '_'
         } else {
            c
         }
      })
      .take(100)
      .collect::<String>();
   text.trim().trim_end_matches(['.', ' ']).to_owned()
}

pub fn path(template: &str, info: &Info, after: &str, before: &str, today: &str) -> String {
   let mut filled = String::new();
   let mut chars = template.chars();
   while let Some(c) = chars.next() {
      if c != '%' {
         filled.push(c);
         continue;
      }
      let value = match chars.next() {
         Some('g') => info.guild_id.clone(),
         Some('G') => info.guild.clone(),
         Some('t') => info.category_id.clone(),
         Some('T') => info.category.clone(),
         Some('c') => info.channel_id.clone(),
         Some('C') => info.channel.clone(),
         Some('p') => info.position.to_string(),
         Some('P') => info.category_position.to_string(),
         Some('a') => after.to_owned(),
         Some('b') => before.to_owned(),
         Some('d') => today.to_owned(),
         Some('%') | None => "%".to_owned(),
         Some(other) => format!("%{other}"),
      };
      filled.push_str(&value.replace(['/', '\\'], "_"));
   }
   let parts = filled
      .split('/')
      .map(part)
      .filter(|part| !part.is_empty())
      .collect::<Vec<_>>();
   if parts.is_empty() {
      info.channel_id.clone()
   } else {
      parts.join("/")
   }
}
