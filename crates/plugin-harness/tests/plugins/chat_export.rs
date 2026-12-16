use std::{
   env,
   fs,
   process,
   time::Duration,
};

use phoenix_runtime::MenuTarget;
use plugin_harness::{
   Api,
   Message,
   Method,
   scenario,
};
use serde_json::{
   Value,
   json,
};

fn get(path: &str) -> Api {
   Api::Other {
      method: Method::Get,
      path:   path.to_owned(),
   }
}

fn history(channel: u64, after: u64) -> Api {
   get(&format!(
      "/channels/{channel}/messages?after={after}&limit=100"
   ))
}

fn dm() -> Value {
   json!({"id": "1", "type": 1, "recipients": [{"id": "7", "username": "sam"}]})
}

fn chat() -> Value {
   let author = json!({"id": "7", "username": "sam", "global_name": null});
   json!([
      {"id": "101", "content": "**bold** <script>x</script>", "author": author},
      {"id": "100", "content": "hello there", "author": author, "attachments": []},
   ])
}

fn saved(path: &str) -> String {
   let file = env::temp_dir()
      .join(format!("sunbird-harness-{}", process::id()))
      .join("sunbird/files/chat-export")
      .join(path);
   fs::read_to_string(&file).unwrap_or_else(|err| panic!("{}: {err}", file.display()))
}

const WAIT: Duration = Duration::from_secs(2);

scenario!(writes_escaped_html_oldest_first, |app| {
   app.answer(get("/channels/1"), 200, &dm());
   app.answer(history(1, 0), 200, &chat());
   app.answer(history(1, 101), 200, &json!([]));

   app.action().press_row(0, &Message::new(100));
   app.elapse(WAIT);

   assert_eq!(app.requests(), [
      get("/channels/1"),
      history(1, 0),
      history(1, 101)
   ]);
   let page = saved("Direct Messages/sam [1].html");
   assert!(
      page.find("hello there").unwrap() < page.find("<b>bold</b>").unwrap(),
      "{page}"
   );
   assert!(page.contains("&lt;script&gt;"), "{page}");
   assert!(!page.contains("<script>"), "{page}");
});

scenario!(filters_and_splits_json_into_parts, |app| {
   app.setting("format").pick("json");
   app.setting("partition").text("1");
   app.setting("filter").text("from:sam (hello | bold) -missing");
   app.answer(get("/channels/1"), 200, &dm());
   app.answer(history(1, 0), 200, &chat());
   app.answer(history(1, 101), 200, &json!([]));

   app.action().press_row(0, &Message::new(100));
   app.elapse(WAIT);

   let part = |path: &str| serde_json::from_str::<Value>(&saved(path)).unwrap();
   assert_eq!(
      part("Direct Messages/sam [1].json")["messages"][0]["id"],
      "100"
   );
   assert_eq!(
      part("Direct Messages/sam [1] [part 2].json")["messages"][0]["id"],
      "101"
   );
});

scenario!(exports_a_server_and_skips_what_it_cannot_read, |app| {
   app.answer(
      get("/guilds/5"),
      200,
      &json!({"id": "5", "name": "Den", "roles": []}),
   );
   app.answer(
      get("/guilds/5/channels"),
      200,
      &json!([
         {"id": "3", "type": 0, "name": "secret", "guild_id": "5", "position": 1},
         {"id": "2", "type": 0, "name": "general", "guild_id": "5", "position": 0},
      ]),
   );
   app.answer(history(2, 0), 200, &chat());
   app.answer(history(2, 101), 200, &json!([]));
   app.answer(history(3, 0), 403, &json!({}));

   app.pick_menu(MenuTarget::Guild, 0, 5);
   app.elapse(WAIT);

   assert!(saved("Den/general [2].html").contains("hello there"));
   assert_eq!(
      app.toasts().pop().unwrap(),
      "Saved 2 messages from 1 chats to files/chat-export, 1 you can't read skipped"
   );
});

scenario!(asks_for_nothing_when_the_filter_cannot_be_read, |app| {
   app.setting("filter").text("(hello");

   app.action().press_row(0, &Message::new(100));
   app.elapse(WAIT);

   assert_eq!(app.requests(), []);
});

scenario!(exports_the_dm_with_a_person, |app| {
   app.answer(
      get("/users/@me/channels"),
      200,
      &json!([
         {"id": "2", "type": 3, "recipients": [{"id": "7"}]},
         {"id": "1", "type": 1, "recipients": [{"id": "7"}]},
      ]),
   );
   app.answer(get("/channels/1"), 200, &dm());
   app.answer(history(1, 0), 200, &json!([]));

   app.pick_menu(MenuTarget::User, 0, 7);
   app.elapse(WAIT);

   assert_eq!(app.requests(), [
      get("/users/@me/channels"),
      get("/channels/1"),
      history(1, 0)
   ]);
});
