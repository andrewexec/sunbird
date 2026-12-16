use std::time::Duration;

use phoenix_runtime::MenuTarget;
use plugin_harness::{
   Api,
   Method,
   scenario,
};
use serde::Serialize;

#[derive(Serialize)]
struct Search {
   total_results: usize,
   messages:      Vec<[Hit; 1]>,
}

#[derive(Serialize)]
struct Hit {
   id:         String,
   channel_id: String,
   author:     Author,
}

#[derive(Serialize)]
struct Author {
   id: String,
}

fn found(messages: &[(u64, u64)]) -> Search {
   Search {
      total_results: messages.len(),
      messages:      messages
         .iter()
         .map(|&(id, author)| {
            [Hit {
               id:         id.to_string(),
               channel_id: "500".to_owned(),
               author:     Author {
                  id: author.to_string(),
               },
            }]
         })
         .collect(),
   }
}

fn search(under: String, before: Option<u64>, me: u64) -> Api {
   let filter = if under.starts_with("/guilds/") {
      "include_nsfw=true&"
   } else {
      ""
   };
   let before = before.map_or_else(String::new, |id| format!("&max_id={id}"));
   Api::Other {
      method: Method::Get,
      path:   format!(
         "{under}/messages/search?{filter}author_id={me}&pinned=false&sort_by=timestamp&\
         sort_order=desc{before}"
      ),
   }
}

const fn delete(message: u64) -> Api {
   Api::DeleteMessage {
      channel: 500,
      message,
   }
}

const PURGE: Duration = Duration::from_secs(4);

scenario!(deletes_only_my_messages_back_to_the_oldest, |app| {
   let server = app.server();
   let _open = server.channel().open();
   let under = format!("/guilds/{}", server.id());
   let me = app.me();
   let first = search(under.clone(), None, me);
   let next = search(under.clone(), Some(900), me);
   let last = search(under, Some(800), me);
   app.answer(first.clone(), 200, &found(&[(902, me), (901, me + 1), (900, me)]));
   app.answer(next.clone(), 200, &found(&[(800, me)]));
   app.answer(last.clone(), 200, &found(&[]));
   for id in [902, 900, 800] {
      app.reply(delete(id), 204);
   }

   app.pick_menu(MenuTarget::Guild, 0, server.id());
   app.elapse(PURGE + PURGE);

   assert_eq!(app.requests(), [
      first,
      delete(902),
      delete(900),
      next,
      delete(800),
      last
   ]);
   assert_eq!(app.toasts().last().unwrap(), "Purge done. Deleted 3");
});

scenario!(stops_when_picked_again_while_running, |app| {
   let server = app.server();
   let _open = server.channel().open();
   let me = app.me();
   let first = search(format!("/guilds/{}", server.id()), None, me);
   app.answer(first.clone(), 200, &found(&[(902, me), (900, me)]));
   app.reply(delete(902), 204);

   app.pick_menu(MenuTarget::Guild, 0, server.id());
   app.pick_menu(MenuTarget::Guild, 1, server.id());
   app.elapse(PURGE);

   assert_eq!(app.requests(), [first, delete(902)]);
   assert_eq!(app.toasts().last().unwrap(), "Purge stopped. Deleted 1");
});

scenario!(counts_what_discord_will_not_delete, |app| {
   let server = app.server();
   let _open = server.channel().open();
   let under = format!("/guilds/{}", server.id());
   let me = app.me();
   app.answer(search(under.clone(), None, me), 200, &found(&[(902, me), (900, me)]));
   app.answer(search(under, Some(900), me), 200, &found(&[]));
   app.reply(delete(902), 403);
   app.reply(delete(900), 204);

   app.pick_menu(MenuTarget::Guild, 0, server.id());
   app.elapse(PURGE);

   assert_eq!(
      app.toasts().last().unwrap(),
      "Purge done. Deleted 1, Discord refused 1"
   );
});

scenario!(changes_nothing_when_a_date_cannot_be_read, |app| {
   let server = app.server();
   app.setting("from").text("last week");

   app.pick_menu(MenuTarget::Guild, 0, server.id());

   assert_eq!(app.requests(), []);
   assert_eq!(app.toasts(), [
      "Purge: \"last week\" is not a date like 2026-01-31"
   ]);
});

scenario!(only_counts_when_asked_to_count, |app| {
   let server = app.server();
   let first = search(format!("/guilds/{}", server.id()), None, app.me());
   app.answer(first.clone(), 200, &found(&[(900, app.me())]));

   app.pick_menu(MenuTarget::Guild, 1, server.id());

   assert_eq!(app.requests(), [first]);
   assert_eq!(app.toasts(), ["1 of your messages match"]);
});

scenario!(purges_a_forum_through_its_posts, |app| {
   let server = app.server();
   let me = app.me();
   let get = |path: String| {
      Api::Other {
         method: Method::Get,
         path,
      }
   };
   let channel = get("/channels/7".to_owned());
   let posts = get(
      "/channels/7/threads/search?sort_by=creation_time&sort_order=desc&limit=25".to_owned(),
   );
   let found_in_post = get(format!(
      "/guilds/{}/messages/search?include_nsfw=true&author_id={me}&channel_id=500&pinned=false&\
       sort_by=timestamp&sort_order=desc",
      server.id()
   ));
   app.answer(
      channel.clone(),
      200,
      &serde_json::json!({"type": 15, "guild_id": server.id().to_string()}),
   );
   app.answer(
      posts.clone(),
      200,
      &serde_json::json!({"threads": [{"id": "500"}], "has_more": false}),
   );
   app.answer(found_in_post.clone(), 200, &found(&[(900, me)]));

   app.pick_menu(MenuTarget::Channel, 1, 7);
   app.elapse(PURGE);

   assert_eq!(app.requests(), [channel, posts, found_in_post]);
   assert_eq!(app.toasts(), ["1 of your messages match"]);
});
