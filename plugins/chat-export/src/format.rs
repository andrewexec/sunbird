use crate::{
   assets::Assets,
   markdown::Names,
   model::Message,
   time,
};

fn field(text: &str) -> String {
   let guard = if text.starts_with(['=', '+', '-', '@']) {
      "'"
   } else {
      ""
   };
   format!("\"{guard}{}\"", text.replace('"', "\"\""))
}

fn attached(message: &Message, assets: &mut Assets) -> Vec<String> {
   message
      .attachments
      .iter()
      .map(|file| assets.address(&file.url, &format!("{}-{}", file.id, file.filename)))
      .collect()
}

fn files(message: &Message, assets: &mut Assets) -> Vec<String> {
   let stickers = message
      .sticker_items
      .iter()
      .map(|sticker| format!("sticker: {}", sticker.name));
   attached(message, assets)
      .into_iter()
      .chain(stickers)
      .collect()
}

fn reactions(message: &Message) -> String {
   message
      .reactions
      .iter()
      .map(|reaction| {
         let name = reaction.emoji.name.as_deref().unwrap_or("?");
         format!("{name} ({})", reaction.count)
      })
      .collect::<Vec<_>>()
      .join(", ")
}

fn content(message: &Message, names: &Names<'_>, markdown: bool) -> String {
   if let Some(event) = message.event() {
      return format!("{} {event}", message.author.name());
   }
   if markdown {
      names.plain(&message.content)
   } else {
      message.content.clone()
   }
}

fn date(message: &Message, names: &Names<'_>) -> String {
   time::format(time::of_id(message.number()), names.offset, names.style)
}

pub fn json(raw: &str, message: &Message, assets: &mut Assets) -> String {
   let saved = attached(message, assets);
   match raw.strip_suffix('}') {
      Some(open) if !saved.is_empty() => {
         let saved = serde_json::json!(saved);
         format!("{open},\"saved_files\":{saved}}}")
      },
      _ => raw.to_owned(),
   }
}

pub fn csv(message: &Message, names: &Names<'_>, markdown: bool, assets: &mut Assets) -> String {
   format!(
      "{},{},{},{},{},{}\r\n",
      field(&message.author.id),
      field(&message.author.username),
      field(&date(message, names)),
      field(&content(message, names, markdown)),
      field(&files(message, assets).join(" ")),
      field(&reactions(message)),
   )
}

pub fn text(message: &Message, names: &Names<'_>, markdown: bool, assets: &mut Assets) -> String {
   let pinned = if message.pinned { " (pinned)" } else { "" };
   let mut out = format!(
      "[{}] {}{pinned}\n{}\n",
      date(message, names),
      message.author.username,
      content(message, names, markdown)
   );
   let files = files(message, assets);
   if !files.is_empty() {
      out.push_str("{Attachments}\n");
      for file in files {
         out.push_str(&format!("{file}\n"));
      }
   }
   for embed in &message.embeds {
      out.push_str("{Embed}\n");
      for line in [&embed.title, &embed.url, &embed.description]
         .into_iter()
         .flatten()
      {
         out.push_str(&format!("{line}\n"));
      }
      for field in &embed.fields {
         out.push_str(&format!("{}: {}\n", field.name, field.value));
      }
   }
   if !message.reactions.is_empty() {
      out.push_str(&format!("{{Reactions}}\n{}\n", reactions(message)));
   }
   out.push('\n');
   out
}
