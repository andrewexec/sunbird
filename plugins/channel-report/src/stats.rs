use std::collections::HashMap;

use crate::sunbird::plugin::json::Value;

const TOP: usize = 10;
const FOUND: usize = 20;
const SHOWN_CHARS: usize = 100;

#[derive(Default)]
pub struct Stats {
   find:        String,
   read:        u64,
   attachments: u64,
   newest:      String,
   oldest:      String,
   authors:     HashMap<String, u64>,
   mentioned:   HashMap<String, u64>,
   domains:     HashMap<String, u64>,
   reacted:     Vec<(u64, String)>,
   found:       Vec<String>,
}

fn name(user: &Value) -> Option<String> {
   user.get("username")?.text()
}

fn line(author: &str, text: &str) -> String {
   let text = text.replace(['\n', '\r'], " ");
   let shown = text.chars().take(SHOWN_CHARS).collect::<String>();
   format!("{author}: {shown}")
}

fn domain(word: &str) -> Option<&str> {
   let rest = word
      .strip_prefix("https://")
      .or_else(|| word.strip_prefix("http://"))?;
   rest
      .split(['/', '?', '#', ')', '>'])
      .next()
      .filter(|host| !host.is_empty())
}

fn ranked(counts: &HashMap<String, u64>) -> Vec<String> {
   let mut rows = counts.iter().collect::<Vec<_>>();
   rows.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
   rows
      .into_iter()
      .take(TOP)
      .map(|(name, count)| format!("{name}: {count}"))
      .collect()
}

impl Stats {
   pub fn new(find: String) -> Self {
      Self {
         find,
         ..Self::default()
      }
   }

   pub fn add(&mut self, message: &Value) {
      let text = |key: &str| {
         message
            .get(key)
            .and_then(|value| value.text())
            .unwrap_or_default()
      };
      let content = text("content");
      let day = text("timestamp").chars().take(10).collect::<String>();
      if self.read == 0 {
         self.newest.clone_from(&day);
      }
      self.oldest = day;
      self.read += 1;
      let author = message
         .get("author")
         .and_then(|author| name(&author))
         .unwrap_or_else(|| "unknown".to_owned());
      *self.authors.entry(author.clone()).or_default() += 1;
      if let Some(mentions) = message.get("mentions") {
         for user in mentions.items().iter().filter_map(name) {
            *self.mentioned.entry(user).or_default() += 1;
         }
      }
      self.attachments += message
         .get("attachments")
         .map_or(0, |files| files.items().len() as u64);
      for host in content.split_whitespace().filter_map(domain) {
         *self.domains.entry(host.to_owned()).or_default() += 1;
      }
      let reactions = message.get("reactions").map_or(0, |reactions| {
         reactions
            .items()
            .iter()
            .filter_map(|reaction| reaction.get("count")?.unsigned())
            .sum::<u64>()
      });
      if reactions > 0 {
         self.reacted.push((reactions, line(&author, &content)));
      }
      if !self.find.is_empty()
         && self.found.len() < FOUND
         && content.to_lowercase().contains(&self.find)
      {
         self.found.push(line(&author, &content));
      }
   }

   pub fn sections(&self) -> Vec<(String, Vec<String>)> {
      let mut reacted = self.reacted.clone();
      reacted.sort_by_key(|row| std::cmp::Reverse(row.0));
      let mut sections = vec![
         ("Overview".to_owned(), vec![
            format!("{} messages from {} people", self.read, self.authors.len()),
            format!("{} to {}", self.oldest, self.newest),
            format!("{} attachments", self.attachments),
         ]),
         ("Most active".to_owned(), ranked(&self.authors)),
         ("Most mentioned".to_owned(), ranked(&self.mentioned)),
         (
            "Most reacted".to_owned(),
            reacted
               .into_iter()
               .take(TOP)
               .map(|(count, line)| format!("{count} reactions, {line}"))
               .collect(),
         ),
         ("Most linked sites".to_owned(), ranked(&self.domains)),
      ];
      if !self.find.is_empty() {
         sections.push((format!("Holding \"{}\"", self.find), self.found.clone()));
      }
      sections
   }
}
