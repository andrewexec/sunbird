use std::collections::HashMap;

use crate::{
   model::User,
   time::{
      self,
      Style,
   },
};

const DEPTH: u8 = 6;

pub struct Names<'a> {
   pub users:    &'a [User],
   pub roles:    &'a HashMap<String, String>,
   pub channels: &'a HashMap<String, String>,
   pub style:    Style,
   pub offset:   i32,
}

enum Tag {
   Text(String),
   Emoji {
      name:     String,
      id:       String,
      animated: bool,
   },
}

pub fn escaped(text: &str) -> String {
   text
      .replace('&', "&amp;")
      .replace('<', "&lt;")
      .replace('>', "&gt;")
      .replace('"', "&quot;")
}

fn digits(text: &str) -> bool {
   !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

impl Names<'_> {
   fn tag(&self, text: &str) -> Option<(Tag, usize)> {
      let inner = text.strip_prefix('<')?;
      let inner = &inner[..inner.find('>')?];
      let length = inner.len() + 2;
      let known = |names: &HashMap<String, String>, id: &str, mark: char| {
         let name = names.get(id).map_or("unknown", String::as_str);
         Tag::Text(format!("{mark}{name}"))
      };
      let tag = if let Some(id) = inner.strip_prefix("@&").filter(|id| digits(id)) {
         known(self.roles, id, '@')
      } else if let Some(id) = inner
         .strip_prefix("@!")
         .or_else(|| inner.strip_prefix('@'))
         .filter(|id| digits(id))
      {
         let user = self.users.iter().find(|user| user.id == id);
         Tag::Text(format!("@{}", user.map_or("unknown", User::name)))
      } else if let Some(id) = inner.strip_prefix('#').filter(|id| digits(id)) {
         known(self.channels, id, '#')
      } else if let Some(stamp) = inner.strip_prefix("t:") {
         let seconds = stamp.split(':').next()?.parse::<u64>().ok()?;
         Tag::Text(time::format(
            seconds.saturating_mul(1000),
            self.offset,
            self.style,
         ))
      } else {
         let (animated, rest) = match inner.strip_prefix("a:") {
            Some(rest) => (true, rest),
            None => (false, inner.strip_prefix(':')?),
         };
         let (name, id) = rest.split_once(':')?;
         if !digits(id) {
            return None;
         }
         Tag::Emoji {
            name: name.to_owned(),
            id: id.to_owned(),
            animated,
         }
      };
      Some((tag, length))
   }

   pub fn plain(&self, text: &str) -> String {
      let mut out = String::new();
      let mut rest = text;
      while let Some(at) = rest.find('<') {
         out.push_str(&rest[..at]);
         rest = &rest[at..];
         let length = match self.tag(rest) {
            Some((Tag::Text(text), length)) => {
               out.push_str(&text);
               length
            },
            Some((Tag::Emoji { name, .. }, length)) => {
               out.push_str(&format!(":{name}:"));
               length
            },
            None => {
               out.push('<');
               1
            },
         };
         rest = &rest[length..];
      }
      out.push_str(rest);
      out
   }

   pub fn html(&self, text: &str, emoji: &mut dyn FnMut(&str, bool) -> String) -> String {
      let mut out = String::new();
      for (index, part) in text.split("```").enumerate() {
         if index % 2 == 1 {
            let code = part
               .split_once('\n')
               .filter(|(language, _)| !language.contains(' '))
               .map_or(part, |(_, code)| code);
            out.push_str(&format!("<pre>{}</pre>", escaped(code)));
         } else {
            self.lines(part, &mut out, emoji);
         }
      }
      out
   }

   fn lines(&self, text: &str, out: &mut String, emoji: &mut dyn FnMut(&str, bool) -> String) {
      let (mut open, mut rest_quoted) = (false, false);
      let mut lines = text.split('\n').peekable();
      while let Some(mut line) = lines.next() {
         if let Some(quoted) = line.strip_prefix(">>> ") {
            rest_quoted = true;
            line = quoted;
         }
         let quoted = line.strip_prefix("> ");
         if (quoted.is_some() || rest_quoted) && !open {
            out.push_str("<blockquote>");
            open = true;
         }
         line = quoted.unwrap_or(line);
         let heading = [("### ", "h3"), ("## ", "h2"), ("# ", "h1"), ("-# ", "small")]
            .into_iter()
            .find_map(|(mark, tag)| Some((line.strip_prefix(mark)?, tag)));
         if let Some((line, tag)) = heading {
            out.push_str(&format!("<{tag}>"));
            self.inline(line, DEPTH, out, emoji);
            out.push_str(&format!("</{tag}>"));
         } else {
            if let Some(item) = line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")) {
               out.push_str("• ");
               line = item;
            }
            self.inline(line, DEPTH, out, emoji);
         }
         let ends = open && !rest_quoted && !lines.peek().is_some_and(|l| l.starts_with("> "));
         if ends {
            out.push_str("</blockquote>");
            open = false;
         } else if lines.peek().is_some() && heading.is_none() {
            out.push('\n');
         }
      }
      if open {
         out.push_str("</blockquote>");
      }
   }

   fn inline(
      &self,
      text: &str,
      depth: u8,
      out: &mut String,
      emoji: &mut dyn FnMut(&str, bool) -> String,
   ) {
      const MARKS: [(&str, &str, &str); 6] = [
         ("**", "<b>", "</b>"),
         ("__", "<u>", "</u>"),
         ("~~", "<s>", "</s>"),
         ("||", "<span class=\"spoiler\" tabindex=\"0\">", "</span>"),
         ("*", "<i>", "</i>"),
         ("_", "<i>", "</i>"),
      ];
      let mut at = 0;
      while at < text.len() {
         let rest = &text[at..];
         if let Some(next) = rest.strip_prefix('\\').and_then(|rest| rest.chars().next())
            && next.is_ascii_punctuation()
         {
            out.push_str(&escaped(&next.to_string()));
            at += 2;
            continue;
         }
         if let Some(body) = rest.strip_prefix('`')
            && let Some(end) = body.find('`').filter(|&end| end > 0)
         {
            out.push_str(&format!("<code>{}</code>", escaped(&body[..end])));
            at += end + 2;
            continue;
         }
         if let Some((tag, length)) = self.tag(rest) {
            match tag {
               Tag::Text(text) => {
                  out.push_str(&format!(
                     "<span class=\"mention\">{}</span>",
                     escaped(&text)
                  ));
               },
               Tag::Emoji { name, id, animated } => {
                  out.push_str(&format!(
                     "<img class=\"emoji\" alt=\":{0}:\" title=\":{0}:\" src=\"{1}\">",
                     escaped(&name),
                     escaped(&emoji(&id, animated)),
                  ));
               },
            }
            at += length;
            continue;
         }
         if rest.starts_with("https://") || rest.starts_with("http://") {
            let end = rest
               .find(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '"'))
               .unwrap_or(rest.len());
            let address = rest[..end].trim_end_matches(['.', ',', ')', ':']);
            let url = escaped(address);
            out.push_str(&format!("<a href=\"{url}\">{url}</a>"));
            at += address.len();
            continue;
         }
         if let Some((label, url, length)) = link(rest) {
            out.push_str(&format!(
               "<a href=\"{}\">{}</a>",
               escaped(url),
               escaped(label)
            ));
            at += length;
            continue;
         }
         let in_word = text[..at]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric);
         let marked = MARKS.iter().find_map(|&(mark, open, close)| {
            if depth == 0 || (mark == "_" && in_word) {
               return None;
            }
            let body = rest.strip_prefix(mark)?;
            let end = body.find(mark).filter(|&end| end > 0)?;
            Some((&body[..end], open, close, end + 2 * mark.len()))
         });
         if let Some((body, open, close, length)) = marked {
            out.push_str(open);
            self.inline(body, depth - 1, out, emoji);
            out.push_str(close);
            at += length;
            continue;
         }
         let Some(next) = rest.chars().next() else {
            break;
         };
         out.push_str(&escaped(&next.to_string()));
         at += next.len_utf8();
      }
   }
}

fn link(text: &str) -> Option<(&str, &str, usize)> {
   let (label, rest) = text.strip_prefix('[')?.split_once("](")?;
   let (url, _) = rest.split_once(')')?;
   let address = url.trim_start_matches('<').trim_end_matches('>');
   let web = address.starts_with("https://") || address.starts_with("http://");
   (web && !label.contains('\n') && !address.contains(char::is_whitespace)).then_some((
      label,
      address,
      label.len() + url.len() + 4,
   ))
}
