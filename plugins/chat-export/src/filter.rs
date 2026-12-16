use crate::model::{
   Message,
   User,
};

const DEPTH: u8 = 32;

enum Token {
   Open,
   Close,
   And,
   Or,
   Not,
   Term {
      key:    Option<String>,
      value:  String,
      quoted: bool,
   },
}

pub enum Filter {
   All(Vec<Filter>),
   Any(Vec<Filter>),
   Not(Box<Filter>),
   From(String),
   Mentions(String),
   Has(Has),
   Word(String),
   Phrase(String),
}

#[derive(Clone, Copy)]
pub enum Has {
   Link,
   Embed,
   File,
   Video,
   Image,
   Sound,
   Sticker,
   Pin,
}

fn tokens(text: &str) -> Vec<Token> {
   let mut out = Vec::new();
   let mut chars = text.chars().peekable();
   while let Some(&c) = chars.peek() {
      let simple = match c {
         '(' => Some(Token::Open),
         ')' => Some(Token::Close),
         '&' => Some(Token::And),
         '|' => Some(Token::Or),
         '-' | '~' => Some(Token::Not),
         _ => None,
      };
      if let Some(token) = simple {
         chars.next();
         out.push(token);
         continue;
      }
      if c.is_whitespace() {
         chars.next();
         continue;
      }
      let (mut key, mut value, mut quoted) = (None, String::new(), false);
      let mut quote = None;
      while let Some(&c) = chars.peek() {
         if quote.is_none() && (c.is_whitespace() || matches!(c, '(' | ')' | '&' | '|')) {
            break;
         }
         chars.next();
         match c {
            '\\' => value.extend(chars.next()),
            '"' | '\'' if quote.is_none() && value.is_empty() => {
               quote = Some(c);
               quoted = true;
            },
            c if quote == Some(c) => break,
            ':' if quote.is_none() && key.is_none() => {
               let name = value.to_lowercase();
               if matches!(name.as_str(), "from" | "mentions" | "has") {
                  key = Some(name);
                  value.clear();
               } else {
                  value.push(':');
               }
            },
            c => value.push(c),
         }
      }
      out.push(Token::Term { key, value, quoted });
   }
   out
}

struct Parser {
   tokens: std::iter::Peekable<std::vec::IntoIter<Token>>,
}

impl Parser {
   fn any(&mut self, depth: u8) -> Result<Filter, String> {
      let mut options = vec![self.all(depth)?];
      while matches!(self.tokens.peek(), Some(Token::Or)) {
         self.tokens.next();
         options.push(self.all(depth)?);
      }
      Ok(Filter::Any(options))
   }

   fn all(&mut self, depth: u8) -> Result<Filter, String> {
      let mut parts = vec![self.one(depth)?];
      loop {
         match self.tokens.peek() {
            None | Some(Token::Or | Token::Close) => return Ok(Filter::All(parts)),
            Some(Token::And) => {
               self.tokens.next();
            },
            Some(_) => {},
         }
         parts.push(self.one(depth)?);
      }
   }

   fn one(&mut self, depth: u8) -> Result<Filter, String> {
      let depth = depth.checked_sub(1).ok_or("the filter is nested too deeply")?;
      match self.tokens.next() {
         Some(Token::Not) => Ok(Filter::Not(Box::new(self.one(depth)?))),
         Some(Token::Open) => {
            let inner = self.any(depth)?;
            match self.tokens.next() {
               Some(Token::Close) => Ok(inner),
               _ => Err("a bracket in the filter is not closed".to_owned()),
            }
         },
         Some(Token::Term { key, value, quoted }) => term(key.as_deref(), &value, quoted),
         _ => Err("the filter is missing a term".to_owned()),
      }
   }
}

fn term(key: Option<&str>, value: &str, quoted: bool) -> Result<Filter, String> {
   let value = value.to_lowercase();
   Ok(match key {
      Some("from") => Filter::From(value),
      Some("mentions") => Filter::Mentions(value),
      Some(_) => {
         Filter::Has(match value.as_str() {
            "link" => Has::Link,
            "embed" => Has::Embed,
            "file" => Has::File,
            "video" => Has::Video,
            "image" => Has::Image,
            "sound" => Has::Sound,
            "sticker" => Has::Sticker,
            "pin" => Has::Pin,
            other => return Err(format!("the filter has no has:{other}")),
         })
      },
      None if quoted => Filter::Phrase(value),
      None => Filter::Word(value),
   })
}

pub fn parse(text: &str) -> Result<Option<Filter>, String> {
   if text.trim().is_empty() {
      return Ok(None);
   }
   let mut parser = Parser {
      tokens: tokens(text).into_iter().peekable(),
   };
   let filter = parser.any(DEPTH)?;
   match parser.tokens.next() {
      None => Ok(Some(filter)),
      Some(_) => Err("the filter has an extra bracket".to_owned()),
   }
}

fn is(user: &User, name: &str) -> bool {
   let tag = user
      .discriminator
      .as_ref()
      .map(|number| format!("{}#{number}", user.username).to_lowercase());
   user.id == name
      || user.username.to_lowercase() == name
      || user.name().to_lowercase() == name
      || tag.as_deref() == Some(name)
}

fn word(text: &str, word: &str) -> bool {
   text.match_indices(word).any(|(at, _)| {
      let before = text[..at].chars().next_back();
      let after = text[at + word.len()..].chars().next();
      !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
   })
}

impl Has {
   fn holds(self, message: &Message) -> bool {
      let file = |kind: &str| {
         message.attachments.iter().any(|file| {
            file
               .content_type
               .as_deref()
               .is_some_and(|content| content.starts_with(kind))
         })
      };
      match self {
         Self::Link => message.content.contains("http://") || message.content.contains("https://"),
         Self::Embed => !message.embeds.is_empty(),
         Self::File => !message.attachments.is_empty(),
         Self::Video => file("video/"),
         Self::Image => file("image/"),
         Self::Sound => file("audio/"),
         Self::Sticker => !message.sticker_items.is_empty(),
         Self::Pin => message.pinned,
      }
   }
}

impl Filter {
   pub fn matches(&self, message: &Message) -> bool {
      match self {
         Self::All(parts) => parts.iter().all(|part| part.matches(message)),
         Self::Any(parts) => parts.iter().any(|part| part.matches(message)),
         Self::Not(inner) => !inner.matches(message),
         Self::From(name) => is(&message.author, name),
         Self::Mentions(name) => message.mentions.iter().any(|user| is(user, name)),
         Self::Has(has) => has.holds(message),
         Self::Word(text) => word(&message.content.to_lowercase(), text),
         Self::Phrase(text) => message.content.to_lowercase().contains(text),
      }
   }
}
