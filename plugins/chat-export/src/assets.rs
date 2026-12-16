use std::collections::HashSet;

use crate::sunbird::plugin::{
   http,
   storage,
};

const HOSTS: [&str; 3] = [
   "https://cdn.discordapp.com/",
   "https://media.discordapp.net/",
   "https://images-ext-",
];

#[derive(Default)]
pub struct Assets {
   folder:     Option<String>,
   href:       String,
   have:       HashSet<String>,
   waiting:    Vec<(String, String)>,
   pub failed: u64,
}

fn safe(name: &str) -> String {
   let name = name
      .chars()
      .map(|c| {
         if c.is_alphanumeric() || matches!(c, '.' | '-' | '_') {
            c
         } else {
            '_'
         }
      })
      .collect::<Vec<_>>();
   if name.len() <= 60 {
      return name.into_iter().collect();
   }
   name[..30].iter().chain(&name[name.len() - 30..]).collect()
}

fn encoded(path: &str) -> String {
   path
      .replace('%', "%25")
      .replace(' ', "%20")
      .replace('#', "%23")
}

impl Assets {
   pub fn new(folder: String, href: String, reuse: bool) -> Self {
      let have = if reuse {
         storage::list_files(&folder).into_iter().collect()
      } else {
         HashSet::new()
      };
      Self {
         folder: Some(folder),
         href,
         have,
         ..Self::default()
      }
   }

   pub fn address(&mut self, url: &str, name: &str) -> String {
      if self.folder.is_none() || !HOSTS.iter().any(|host| url.starts_with(host)) {
         return url.to_owned();
      }
      let name = safe(name);
      if self.have.insert(name.clone()) {
         self.waiting.push((url.to_owned(), name.clone()));
      }
      encoded(&format!("{}/{name}", self.href))
   }

   pub async fn download(&mut self) {
      let Some(folder) = self.folder.clone() else {
         return;
      };
      for (url, name) in std::mem::take(&mut self.waiting) {
         let fetched = http::fetch(http::Request {
            method: http::Method::Get,
            url,
            headers: Vec::new(),
            body: None,
         })
         .await;
         let saved = fetched.is_ok_and(|response| {
            response.status == 200
               && storage::write_file(&format!("{folder}/{name}"), &response.body, false).is_ok()
         });
         self.failed += u64::from(!saved);
      }
   }
}
