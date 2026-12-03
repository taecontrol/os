use std::fs::OpenOptions;
use std::io::{ErrorKind, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::PathBuf;

use laravel::console::{Console, command};

use crate::push::{self, KEY_SETTING};

const OWNER_ONLY: u32 = 0o600;

#[command("push:key", about = "Write a new push key to a file only you can read")]
pub async fn write_key(
    #[arg(help = "The new file to write the key to")] path: PathBuf,
    console: &mut Console,
) -> laravel::Result<u8> {
    let shown = path.display();
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(OWNER_ONLY)
        .open(&path);
    let mut file = match file {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            console.error(format!("`{shown}` already exists. Name a new file."));
            return Ok(1);
        }
        Err(error) => {
            console.error(format!("OS couldn't create `{shown}`: {error}."));
            return Ok(1);
        }
    };

    file.write_all(push::new_private_key()?.as_bytes())?;
    file.sync_all()?;

    console.success(format!("Wrote a new push key to `{shown}`."));
    console.line(format!(
        "Set {KEY_SETTING} to the contents of `{shown}` in this installation's environment, then delete the file."
    ));

    Ok(0)
}
