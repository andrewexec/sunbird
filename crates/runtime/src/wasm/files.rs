use std::{
   fs,
   io::{
      self,
      Read as _,
      Write as _,
   },
   path::{
      Component,
      Path,
      PathBuf,
   },
};

const READ_LIMIT: u64 = 32 * 1024 * 1024;

pub(super) fn folder(storage: &Path) -> Option<PathBuf> {
   let home = storage.parent()?.parent()?;
   Some(home.join("files").join(storage.file_stem()?))
}

fn inside(folder: &Path, path: &str) -> Option<PathBuf> {
   let odd = |c: char| c.is_control() || matches!(c, '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|');
   let plain = Path::new(path)
      .components()
      .all(|part| matches!(part, Component::Normal(_)));
   (plain && !path.chars().any(odd)).then(|| folder.join(path))
}

fn refused() -> io::Error {
   io::Error::new(io::ErrorKind::InvalidInput, "not a path in the plugin's folder")
}

pub(super) fn read(folder: &Path, path: &str) -> Option<Vec<u8>> {
   let file = fs::File::open(inside(folder, path)?).ok()?;
   let mut bytes = Vec::new();
   file.take(READ_LIMIT + 1).read_to_end(&mut bytes).ok()?;
   (bytes.len() as u64 <= READ_LIMIT).then_some(bytes)
}

pub(super) fn write(folder: &Path, path: &str, bytes: &[u8], append: bool) -> io::Result<()> {
   let target = inside(folder, path)
      .filter(|_| !path.is_empty())
      .ok_or_else(refused)?;
   if let Some(parent) = target.parent() {
      fs::create_dir_all(parent)?;
   }
   fs::OpenOptions::new()
      .create(true)
      .write(true)
      .append(append)
      .truncate(!append)
      .open(target)?
      .write_all(bytes)
}

pub(super) fn list(folder: &Path, path: &str) -> Vec<String> {
   let Some(entries) = inside(folder, path).and_then(|path| fs::read_dir(path).ok()) else {
      return Vec::new();
   };
   let mut names = entries
      .filter_map(Result::ok)
      .filter_map(|entry| {
         let mut name = entry.file_name().into_string().ok()?;
         if entry.file_type().ok()?.is_dir() {
            name.push('/');
         }
         Some(name)
      })
      .collect::<Vec<_>>();
   names.sort_unstable();
   names
}

#[cfg(test)]
mod tests {
   use super::*;

   #[test]
   fn keeps_paths_inside_the_folder() {
      let folder = Path::new("files/plugin");
      for escape in ["../other", "a/../../b", "/etc/passwd", "C:/x", "a\\..\\..\\b"] {
         assert_eq!(inside(folder, escape), None, "{escape}");
      }
      assert_eq!(inside(folder, "a/b.txt"), Some(folder.join("a/b.txt")));
   }

   #[test]
   fn sits_beside_storage() {
      assert_eq!(
         folder(Path::new("home/storage/chat-export.json")),
         Some(PathBuf::from("home/files/chat-export"))
      );
   }
}
