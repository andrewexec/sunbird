use std::{
   collections::HashMap,
   rc::Rc,
};

use crate::{
   Threads,
   discord::{
      self,
      Fail,
   },
   model::Channel,
   name::Info,
};

#[derive(Clone, Copy)]
pub enum Job {
   Channel {
      id:     u64,
      listed: bool,
   },
   Server(u64),
   Dms,
   Everything,
}

#[derive(Default)]
pub struct Server {
   id:           String,
   name:         String,
   pub roles:    HashMap<String, String>,
   pub channels: HashMap<String, String>,
   list:         Vec<Channel>,
}

pub struct Target {
   pub channel: u64,
   pub info:    Info,
   pub server:  Rc<Server>,
}

async fn server(id: &str) -> Result<Rc<Server>, Fail> {
   let guild = discord::guild(id).await?;
   let list = discord::guild_channels(id).await?;
   Ok(Rc::new(Server {
      roles: guild
         .roles
         .into_iter()
         .map(|role| (role.id, role.name))
         .collect(),
      channels: list
         .iter()
         .map(|channel| {
            (
               channel.id.clone(),
               channel.name.clone().unwrap_or_default(),
            )
         })
         .collect(),
      id: guild.id,
      name: guild.name,
      list,
   }))
}

fn target(server: &Rc<Server>, channel: &Channel) -> Option<Target> {
   let listed = |id: &String| server.list.iter().find(|known| known.id == *id);
   let mut parent = channel.parent_id.as_ref().and_then(listed);
   if parent.is_some_and(|parent| parent.kind != 4) {
      parent = parent
         .and_then(|parent| parent.parent_id.as_ref())
         .and_then(listed);
   }
   Some(Target {
      channel: channel.id.parse().ok()?,
      info:    Info {
         guild_id:          server.id.clone(),
         guild:             server.name.clone(),
         category_id:       parent.map(|c| c.id.clone()).unwrap_or_default(),
         category:          parent.and_then(|c| c.name.clone()).unwrap_or_default(),
         channel_id:        channel.id.clone(),
         channel:           channel.name.clone().unwrap_or_default(),
         position:          channel.position.unwrap_or_default(),
         category_position: parent.and_then(|c| c.position).unwrap_or_default(),
      },
      server:  Rc::clone(server),
   })
}

async fn expand(
   server: &Rc<Server>,
   channel: &Channel,
   include: Threads,
   out: &mut Vec<Target>,
) -> Result<(), Fail> {
   if !matches!(channel.kind, 15 | 16) {
      out.extend(target(server, channel));
   }
   if include == Threads::None || matches!(channel.kind, 2 | 13) {
      return Ok(());
   }
   match discord::threads(&channel.id, include == Threads::Active).await {
      Ok(threads) => {
         out.extend(threads.iter().filter_map(|thread| target(server, thread)));
         Ok(())
      },
      Err(Fail::Hidden) => Ok(()),
      Err(err) => Err(err),
   }
}

async fn all(
   server: &Rc<Server>,
   category: Option<&str>,
   include: Threads,
   voice: bool,
) -> Result<Vec<Target>, Fail> {
   let mut list = server
      .list
      .iter()
      .filter(|channel| {
         match channel.kind {
            0 | 5 | 15 | 16 => true,
            2 | 13 => voice,
            _ => false,
         }
      })
      .filter(|channel| category.is_none() || channel.parent_id.as_deref() == category)
      .collect::<Vec<_>>();
   list.sort_by_key(|channel| channel.position);
   let mut out = Vec::new();
   for channel in list {
      expand(server, channel, include, &mut out).await?;
   }
   Ok(out)
}

fn dm_target(channel: &Channel) -> Option<Target> {
   let people = channel
      .recipients
      .iter()
      .map(|user| user.name())
      .collect::<Vec<_>>()
      .join(", ");
   Some(Target {
      channel: channel.id.parse().ok()?,
      info:    Info {
         guild: "Direct Messages".to_owned(),
         guild_id: "dm".to_owned(),
         channel_id: channel.id.clone(),
         channel: channel.name.clone().unwrap_or(people),
         ..Info::default()
      },
      server:  Rc::default(),
   })
}

async fn one(id: u64, listed: bool, include: Threads, voice: bool) -> Result<Vec<Target>, Fail> {
   let channel = discord::channel(id).await?;
   let Some(guild) = &channel.guild_id else {
      return Ok(dm_target(&channel).into_iter().collect());
   };
   let server = server(guild).await?;
   if !listed {
      return Ok(target(&server, &channel).into_iter().collect());
   }
   if channel.kind == 4 {
      return all(&server, Some(&channel.id), include, voice).await;
   }
   let include = if matches!(channel.kind, 15 | 16) && include == Threads::None {
      Threads::All
   } else {
      include
   };
   let mut out = Vec::new();
   expand(&server, &channel, include, &mut out).await?;
   Ok(out)
}

pub async fn split(job: Job) -> Result<Vec<Job>, Fail> {
   if !matches!(job, Job::Everything) {
      return Ok(vec![job]);
   }
   let mut jobs = discord::guilds()
      .await?
      .iter()
      .filter_map(|guild| Some(Job::Server(guild.id.parse().ok()?)))
      .collect::<Vec<_>>();
   jobs.push(Job::Dms);
   Ok(jobs)
}

pub async fn list(job: Job, include: Threads, voice: bool) -> Result<Vec<Target>, Fail> {
   match job {
      Job::Channel { id, listed } => one(id, listed, include, voice).await,
      Job::Server(id) => all(&server(&id.to_string()).await?, None, include, voice).await,
      Job::Dms => {
         Ok(discord::dms()
            .await?
            .iter()
            .filter(|channel| matches!(channel.kind, 1 | 3))
            .filter_map(dm_target)
            .collect())
      },
      Job::Everything => Ok(Vec::new()),
   }
}
