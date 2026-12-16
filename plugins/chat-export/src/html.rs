use crate::{
   assets::Assets,
   markdown::{
      Names,
      escaped,
   },
   model::{
      Embed,
      Media,
      Message,
      User,
   },
   time,
};

const GROUP_MS: u64 = 7 * 60 * 1000;

const STYLE: &str = "body{font:15px/1.4 system-ui,sans-serif;margin:0;padding:1em 2em}\
   h1.title{font-size:18px;margin:0}.sub{opacity:.6;margin-bottom:1.5em}\
   .message{display:flex;gap:14px;padding:1px 0}.message.first{margin-top:1em}\
   .side{width:40px;flex:none}.side img{width:40px;height:40px;border-radius:50%}\
   .body{min-width:0;flex:1}.content{white-space:pre-wrap;overflow-wrap:anywhere}\
   time,.edited,.reply,.event{opacity:.6;font-size:12px}a{color:#3b82f6}\
   .mention{background:#5865f233;border-radius:3px;padding:0 2px}\
   .emoji{height:1.4em;vertical-align:bottom}blockquote{margin:0;padding-left:.8em;\
   border-left:4px solid #8886}code,pre{background:#8882;border-radius:4px}pre{padding:.6em;\
   white-space:pre-wrap}code{padding:0 .2em}.spoiler{background:#444;color:transparent}\
   .spoiler:hover,.spoiler:focus{color:inherit;background:#8883}\
   .spoiler:not(:hover):not(:focus) *{visibility:hidden}\
   .attachment img,.attachment video,.embed img{max-width:520px;max-height:400px;display:block;\
   border-radius:6px;margin:.3em 0}.sticker{width:160px}\
   .embed{border-left:4px solid #8886;background:#8881;border-radius:4px;padding:.6em .8em;\
   margin:.3em 0;max-width:520px}.reactions span{display:inline-block;background:#8882;\
   border-radius:8px;padding:1px 8px;margin:2px 4px 0 0}";

pub fn head(dark: bool, title: &str, subtitle: &str) -> String {
   let colors = if dark {
      "body{background:#313338;color:#dbdee1}"
   } else {
      "body{background:#fff;color:#313338}"
   };
   format!(
      "<!doctype html>\n<meta charset=\"utf-8\">\n<meta http-equiv=\"Content-Security-Policy\" \
       content=\"script-src 'none'\">\n<title>{0}</title>\n<style>{STYLE}{colors}</style>\n<h1 \
       class=\"title\">{0}</h1><div class=\"sub\">{1}</div>\n",
      escaped(title),
      escaped(subtitle)
   )
}

fn avatar(user: &User, assets: &mut Assets) -> String {
   let Some(hash) = &user.avatar else {
      let index = (user.id.parse::<u64>().unwrap_or_default() >> 22) % 6;
      return assets.address(
         &format!("https://cdn.discordapp.com/embed/avatars/{index}.png"),
         &format!("avatar-default-{index}.png"),
      );
   };
   assets.address(
      &format!(
         "https://cdn.discordapp.com/avatars/{}/{hash}.png?size=80",
         user.id
      ),
      &format!("avatar-{}-{hash}.png", user.id),
   )
}

fn picture(media: Option<&Media>, name: &str, assets: &mut Assets) -> String {
   let url = media
      .and_then(|media| media.proxy_url.as_ref().or(media.url.as_ref()))
      .filter(|url| url.starts_with("https://"));
   url.map_or_else(String::new, |url| {
      format!(
         "<img alt=\"\" src=\"{}\">",
         escaped(&assets.address(url, name))
      )
   })
}

fn attachments(message: &Message, assets: &mut Assets) -> String {
   let mut out = String::new();
   for file in &message.attachments {
      let kind = file.content_type.as_deref().unwrap_or_default();
      let url = escaped(&assets.address(&file.url, &format!("{}-{}", file.id, file.filename)));
      let name = escaped(&file.filename);
      let shown = if kind.starts_with("image/") {
         format!("<a href=\"{url}\"><img alt=\"{name}\" src=\"{url}\"></a>")
      } else if kind.starts_with("video/") {
         format!("<video controls src=\"{url}\"></video>")
      } else if kind.starts_with("audio/") {
         format!("<audio controls src=\"{url}\"></audio>")
      } else {
         let size = file.size.div_ceil(1024);
         format!("<a href=\"{url}\">{name}</a> <time>{size} KB</time>")
      };
      out.push_str(&format!("<div class=\"attachment\">{shown}</div>"));
   }
   for sticker in &message.sticker_items {
      let name = escaped(&sticker.name);
      if sticker.format_type == 3 {
         out.push_str(&format!("<div>[sticker: {name}]</div>"));
         continue;
      }
      let extension = if sticker.format_type == 4 { "gif" } else { "png" };
      let url = assets.address(
         &format!(
            "https://media.discordapp.net/stickers/{}.{extension}",
            sticker.id
         ),
         &format!("sticker-{}.{extension}", sticker.id),
      );
      out.push_str(&format!(
         "<img class=\"sticker\" alt=\"{name}\" title=\"{name}\" src=\"{}\">",
         escaped(&url)
      ));
   }
   out
}

fn rich(text: &str, names: &Names<'_>, markdown: bool, assets: &mut Assets) -> String {
   if !markdown {
      return escaped(text);
   }
   names.html(text, &mut |id, animated| {
      let extension = if animated { "gif" } else { "png" };
      assets.address(
         &format!("https://cdn.discordapp.com/emojis/{id}.{extension}"),
         &format!("emoji-{id}.{extension}"),
      )
   })
}

fn embed(
   embed: &Embed,
   key: &str,
   names: &Names<'_>,
   markdown: bool,
   assets: &mut Assets,
) -> String {
   let color = embed
      .color
      .map(|color| format!(" style=\"border-color:#{:06x}\"", color & 0x00ff_ffff))
      .unwrap_or_default();
   let mut out = format!("<div class=\"embed\"{color}>");
   if let Some(author) = embed.author.as_ref().and_then(|author| author.name.as_ref()) {
      out.push_str(&format!("<small>{}</small>", escaped(author)));
   }
   if let Some(title) = &embed.title {
      let title = escaped(title);
      match &embed.url {
         Some(url) if url.starts_with("https://") || url.starts_with("http://") => {
            out.push_str(&format!(
               "<div><a href=\"{}\"><b>{title}</b></a></div>",
               escaped(url)
            ));
         },
         _ => out.push_str(&format!("<div><b>{title}</b></div>")),
      }
   }
   if let Some(text) = &embed.description {
      let text = rich(text, names, markdown, assets);
      out.push_str(&format!("<div class=\"content\">{text}</div>"));
   }
   for field in &embed.fields {
      let value = rich(&field.value, names, markdown, assets);
      out.push_str(&format!(
         "<div><b>{}</b><div class=\"content\">{value}</div></div>",
         escaped(&field.name)
      ));
   }
   out.push_str(&picture(
      embed.thumbnail.as_ref(),
      &format!("embed-{key}-thumb"),
      assets,
   ));
   out.push_str(&picture(
      embed.image.as_ref(),
      &format!("embed-{key}-image"),
      assets,
   ));
   if let Some(footer) = embed.footer.as_ref().and_then(|footer| footer.text.as_ref()) {
      out.push_str(&format!("<small>{}</small>", escaped(footer)));
   }
   out.push_str("</div>");
   out
}

fn reactions(message: &Message, names: &Names<'_>, assets: &mut Assets) -> String {
   if message.reactions.is_empty() {
      return String::new();
   }
   let mut out = "<div class=\"reactions\">".to_owned();
   for reaction in &message.reactions {
      let name = reaction.emoji.name.as_deref().unwrap_or("?");
      let shown = match &reaction.emoji.id {
         Some(id) => {
            let tag = if reaction.emoji.animated == Some(true) {
               "a"
            } else {
               ""
            };
            rich(&format!("<{tag}:{name}:{id}>"), names, true, assets)
         },
         None => escaped(name),
      };
      out.push_str(&format!("<span>{shown} {}</span>", reaction.count));
   }
   out.push_str("</div>");
   out
}

pub fn message(
   message: &Message,
   names: &Names<'_>,
   markdown: bool,
   assets: &mut Assets,
   last: &mut Option<(String, u64)>,
) -> String {
   let id = message.number();
   let ms = time::of_id(id);
   let date = time::format(ms, names.offset, names.style);
   let author = escaped(message.author.name());
   if let Some(event) = message.event() {
      *last = None;
      return format!(
         "<div class=\"message first\" id=\"m{id}\"><div class=\"side\"></div><div \
          class=\"event\"><b>{author}</b> {event} <time>{date}</time></div></div>\n"
      );
   }
   let first = message.referenced_message.is_some()
      || !last.as_ref().is_some_and(|(by, at)| {
         *by == message.author.id && ms.saturating_sub(*at) < GROUP_MS
      });
   *last = Some((message.author.id.clone(), ms));
   let class = if first { "message first" } else { "message" };
   let mut out = format!("<div class=\"{class}\" id=\"m{id}\"><div class=\"side\">");
   if first {
      let url = escaped(&avatar(&message.author, assets));
      out.push_str(&format!("<img alt=\"\" src=\"{url}\">"));
   }
   out.push_str("</div><div class=\"body\">");
   if let Some(reply) = &message.referenced_message {
      let preview = names
         .plain(&reply.content)
         .chars()
         .take(100)
         .collect::<String>();
      out.push_str(&format!(
         "<div class=\"reply\"><a href=\"#m{}\">↱ {}: {}</a></div>",
         reply.number(),
         escaped(reply.author.name()),
         escaped(&preview)
      ));
   }
   if first {
      let pinned = if message.pinned { " 📌" } else { "" };
      out.push_str(&format!(
         "<div><b title=\"{}\">{author}</b> <time>{date}</time>{pinned}</div>",
         escaped(&message.author.username)
      ));
   }
   if !message.content.is_empty() {
      let text = rich(&message.content, names, markdown, assets);
      let edited = if message.edited_timestamp.is_some() {
         " <span class=\"edited\">(edited)</span>"
      } else {
         ""
      };
      out.push_str(&format!(
         "<div class=\"content\" title=\"{date}\">{text}{edited}</div>"
      ));
   }
   out.push_str(&attachments(message, assets));
   for (index, shown) in message.embeds.iter().enumerate() {
      let key = format!("{id}-{index}");
      out.push_str(&embed(shown, &key, names, markdown, assets));
   }
   out.push_str(&reactions(message, names, assets));
   out.push_str("</div></div>\n");
   out
}
