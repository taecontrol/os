use laravel::console::{Console, command};

use crate::capabilities;
use crate::modules::{self, Listed, Switch, Turned};

const UNREACHABLE: &str = "OS couldn't reach its database or waited too long for it, so nothing changed. Try again.";

#[command("module:list", about = "List the installed modules and whether each is on")]
pub async fn list(console: &mut Console) -> laravel::Result<u8> {
    let listed = match modules::listing().await {
        Ok(listed) => listed,
        Err(error) => return Ok(unreachable(console, &error)),
    };

    if listed.is_empty() {
        console.line("No modules are installed on this OS. List module keys in MODULES and deploy to install them.");
        return Ok(0);
    }

    let rows: Vec<[String; 4]> = listed
        .iter()
        .map(|module| {
            [
                module.key.to_string(),
                module.name.to_owned(),
                state(module.switch).to_owned(),
                module.since.map_or_else(
                    || "never turned on".to_owned(),
                    |since| since.strftime("%Y-%m-%d %H:%M UTC").to_string(),
                ),
            ]
        })
        .collect();
    console.table(["Key", "Module", "State", "Since"], rows);

    Ok(0)
}

#[command("module:on", about = "Turn an installed module on for every user")]
pub async fn on(
    #[arg(help = "The module's key, as module:list shows it")] key: String,
    console: &mut Console,
) -> laravel::Result<u8> {
    turn(&key, Switch::On, console).await
}

#[command(
    "module:off",
    about = "Turn an installed module off for every user, keeping grants and data"
)]
pub async fn off(
    #[arg(help = "The module's key, as module:list shows it")] key: String,
    console: &mut Console,
) -> laravel::Result<u8> {
    turn(&key, Switch::Off, console).await
}

async fn turn(typed: &str, switch: Switch, console: &mut Console) -> laravel::Result<u8> {
    let typed = typed.trim();
    let listed = match modules::listing().await {
        Ok(listed) => listed,
        Err(error) => return Ok(unreachable(console, &error)),
    };

    let Some(module) = listed.iter().find(|module| module.key.as_str() == typed) else {
        console.error(not_installed(typed, &listed).await);
        return Ok(1);
    };

    let turned = match modules::turn(module.key, switch).await {
        Ok(turned) => turned,
        Err(error) => return Ok(unreachable(console, &error)),
    };

    let name = module.name;
    match (turned, switch) {
        (Turned::Already, _) => console.info(format!("{name} is already {}.", state(switch))),
        (Turned::Changed, Switch::On) => {
            console.success(format!("{name} is on. Agents with a grant can use it from now on."));
        }
        (Turned::Changed, Switch::Off) => {
            console.success(format!(
                "{name} is off. Agents are refused from now on. User grants and stored data are kept."
            ));
            report_running(module, console).await;
        }
    }

    Ok(0)
}

async fn report_running(module: &Listed, console: &mut Console) {
    match modules::running_attempts(module.key).await {
        Ok(0) => {}
        Ok(1) => console.warn(format!(
            "1 {} action that started before this is still running. It finishes or times out within 30 seconds.",
            module.name
        )),
        Ok(count) => console.warn(format!(
            "{count} {} actions that started before this are still running. They finish or time out within 30 seconds.",
            module.name
        )),
        Err(error) => {
            tracing::error!(%error, module = module.key.as_str(), "OS could not count running actions");
            console.warn(format!(
                "OS couldn't check whether {} actions that started before this are still running.",
                module.name
            ));
        }
    }
}

async fn not_installed(typed: &str, listed: &[Listed]) -> String {
    let is_core = capabilities::catalog()
        .await
        .is_ok_and(|catalog| catalog.is_core_area(typed));
    if is_core {
        return format!("`{typed}` is part of OS's Core, which is always on. Only installed modules turn on or off.");
    }

    let installed: Vec<&str> = listed.iter().map(|module| module.key.as_str()).collect();
    if installed.is_empty() {
        return format!("No installed module is named `{typed}`. No modules are installed on this OS.");
    }

    format!(
        "No installed module is named `{typed}`. Installed: {}.",
        installed.join(", ")
    )
}

const fn state(switch: Switch) -> &'static str {
    match switch {
        Switch::On => "on",
        Switch::Off => "off",
    }
}

fn unreachable(console: &mut Console, error: &laravel::Error) -> u8 {
    tracing::error!(%error, "OS could not read or change module state");
    console.error(UNREACHABLE);
    1
}
