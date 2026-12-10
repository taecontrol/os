use std::collections::HashSet;
use std::fmt;

use laravel::auth::Authenticate;
use laravel::config::Config;
use laravel::console::Commands;
use laravel::container::{Container, Registrar};
use laravel::db::{self, Driver, Migrations, col, values};
use laravel::foundation::ServiceProvider;
use laravel::http::{Method, Request, Response};
use laravel::prelude::*;
use laravel::schedule::Schedule;
use laravel::time::Timestamp;
use serde::Serialize;

use crate::capabilities::{Capability, Catalog, Owner};
use crate::config::modules::InstalledModules;
use crate::gate::Availability;
use crate::models::AuditEntry;

pub mod notes;
pub mod tasks;

pub const KEY_MAX_CHARS: usize = 32;
const STILL_RUNNING_SECONDS: i64 = 120;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(transparent)]
pub struct ModuleKey(&'static str);

impl ModuleKey {
    pub const fn new(key: &'static str) -> Self {
        Self(key)
    }

    pub const fn as_str(self) -> &'static str {
        self.0
    }

    fn is_well_formed(self) -> bool {
        self.0.len() <= KEY_MAX_CHARS
            && self.0.starts_with(|ch: char| ch.is_ascii_lowercase())
            && self
                .0
                .chars()
                .all(|ch| ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '_')
    }
}

impl fmt::Display for ModuleKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Switch {
    On,
    Off,
}

impl Switch {
    const fn of(enabled: Option<bool>) -> Self {
        match enabled {
            Some(true) => Self::On,
            Some(false) | None => Self::Off,
        }
    }

    const fn is_enabled(self) -> bool {
        matches!(self, Self::On)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turned {
    Changed,
    Already,
}

type Mounter = Box<dyn Fn(&mut Mount<'_>) + Send + Sync>;
type Checker = Box<dyn Fn(&Config) -> Result<(), String> + Send + Sync>;

pub struct Module {
    key: ModuleKey,
    name: &'static str,
    capabilities: Vec<Capability>,
    mounter: Option<Mounter>,
    checker: Option<Checker>,
}

impl Module {
    pub fn new(key: &'static str, name: &'static str) -> Self {
        Self {
            key: ModuleKey::new(key),
            name,
            capabilities: Vec::new(),
            mounter: None,
            checker: None,
        }
    }

    #[must_use]
    pub fn capability(mut self, capability: impl Into<Capability>) -> Self {
        self.capabilities
            .push(capability.into().owned_by(Owner::Module(self.key)));
        self
    }

    #[must_use]
    pub fn mount(mut self, mounter: impl Fn(&mut Mount<'_>) + Send + Sync + 'static) -> Self {
        self.mounter = Some(Box::new(mounter));
        self
    }

    #[must_use]
    pub fn check(mut self, checker: impl Fn(&Config) -> Result<(), String> + Send + Sync + 'static) -> Self {
        self.checker = Some(Box::new(checker));
        self
    }

    pub const fn key(&self) -> ModuleKey {
        self.key
    }

    pub const fn name(&self) -> &'static str {
        self.name
    }
}

#[derive(Clone, Copy, Debug)]
struct Named {
    key: ModuleKey,
    name: &'static str,
}

pub struct Mount<'a> {
    module: Named,
    app: &'a mut Registrar,
}

impl Mount<'_> {
    pub fn config(&self) -> &Config {
        self.app.config()
    }

    pub fn migrations(&mut self, migrations: Migrations) -> &mut Self {
        self.app.migrations().add(migrations);
        self
    }

    pub fn user_read_routes(&mut self, routes: impl FnOnce(&mut Router) + 'static) -> &mut Self {
        self.app.routing().web(move |route| {
            route.middleware((Authenticate, reads_only)).group(routes);
        });
        self
    }

    pub fn user_write_routes(&mut self, routes: impl FnOnce(&mut Router) + 'static) -> &mut Self {
        let module = self.module;
        self.app.routing().web(move |route| {
            route.middleware((Authenticate, writes_while_on(module))).group(routes);
        });
        self
    }

    pub fn agent_transfer_routes(&mut self, routes: impl FnOnce(&mut Router) + 'static) -> &mut Self {
        let key = self.module.key;
        let prefix = format!("/transfers/{}", key.as_str());
        self.app.routing().routes(move |route| {
            route
                .prefix(&prefix)
                .middleware(crate::transfers::redeem(key))
                .group(routes);
        });
        self
    }

    pub fn schedule(&mut self) -> &mut Schedule {
        self.app.schedule()
    }

    pub fn commands(&mut self) -> &mut Commands {
        self.app.commands()
    }
}

pub(crate) struct Modules {
    shipped: Vec<Module>,
}

impl Modules {
    pub(crate) const fn new(shipped: Vec<Module>) -> Self {
        Self { shipped }
    }

    fn plan(&self, config: &Config) -> Result<(Vec<&Module>, Catalog), String> {
        let mut shipped_keys = HashSet::new();
        for module in &self.shipped {
            if !module.key.is_well_formed() {
                return Err(format!(
                    "module `{}` must be named with lowercase letters, digits, and underscores, starting with a letter, at most {KEY_MAX_CHARS} characters",
                    module.key
                ));
            }
            if !shipped_keys.insert(module.key) {
                return Err(format!("module `{}` is shipped more than once", module.key));
            }
        }

        let mut installed: Vec<&Module> = Vec::new();
        for requested in requested_keys(config) {
            let Some(module) = self.shipped.iter().find(|module| module.key.as_str() == requested) else {
                return Err(unknown_module(&requested, &self.shipped));
            };
            if !installed.iter().any(|chosen| chosen.key == module.key) {
                installed.push(module);
            }
        }

        let mut capabilities = Catalog::core();
        for module in &installed {
            if let Some(checker) = &module.checker {
                checker(config)?;
            }
            capabilities.extend(module.capabilities.iter().cloned());
        }
        let catalog = Catalog::assemble(capabilities)?;

        Ok((installed, catalog))
    }
}

impl ServiceProvider for Modules {
    fn register(&self, app: &mut Registrar) {
        let Ok((installed, catalog)) = self.plan(app.config()) else {
            return;
        };

        let mut named = Vec::with_capacity(installed.len());
        for module in installed {
            let identity = Named {
                key: module.key,
                name: module.name,
            };
            if let Some(mounter) = &module.mounter {
                mounter(&mut Mount { module: identity, app });
            }
            named.push(identity);
        }

        app.instance(catalog);
        app.instance(Installed { modules: named });
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        self.plan(app.config())
            .map(|_| ())
            .map_err(|problem| laravel::Error::msg(format!("OS can't install its modules: {problem}.")))
    }
}

struct Installed {
    modules: Vec<Named>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Listed {
    pub key: ModuleKey,
    pub name: &'static str,
    pub switch: Switch,
    pub since: Option<Timestamp>,
}

#[derive(db::FromRow)]
struct Row {
    key: String,
    enabled: bool,
    updated_at: Timestamp,
}

pub async fn listing() -> laravel::Result<Vec<Listed>> {
    let installed = laravel::resolve::<Installed>().await?;
    let rows: Vec<Row> = db::table("modules").use_write_connection().get().await?;

    Ok(installed
        .modules
        .iter()
        .map(|module| {
            let row = rows.iter().find(|row| row.key == module.key.as_str());
            Listed {
                key: module.key,
                name: module.name,
                switch: Switch::of(row.map(|row| row.enabled)),
                since: row.map(|row| row.updated_at),
            }
        })
        .collect())
}

pub async fn turn(key: ModuleKey, switch: Switch) -> laravel::Result<Turned> {
    let installed = laravel::resolve::<Installed>().await?;
    if !installed.modules.iter().any(|module| module.key == key) {
        return Err(laravel::Error::msg(format!("No installed module is named `{key}`.")));
    }

    let enabled = switch.is_enabled();
    db::transaction_with_attempts(3, async |_| {
        let row = db::table("modules").filter(col("key").eq(key.as_str()));
        let connection = db::default_connection()?;
        if connection.driver() == Driver::Postgres {
            connection.query("SET LOCAL lock_timeout = '5s'").statement().await?;
        }
        crate::config::database::reserve_sqlite_writer().await?;

        let previous: Option<bool> = row.clone().lock_for_update().value("enabled").await?;
        if Switch::of(previous) == switch {
            return Ok(Turned::Already);
        }

        let now = laravel::now().timestamp();
        if previous.is_none() {
            let inserted = db::table("modules")
                .insert_or_ignore(values! {
                    key: key.as_str(),
                    enabled: enabled,
                    updated_at: now,
                })
                .await?;
            if inserted == 1 {
                return Ok(Turned::Changed);
            }
            let current: Option<bool> = row.clone().lock_for_update().value("enabled").await?;
            if Switch::of(current) == switch {
                return Ok(Turned::Already);
            }
        }

        row.update(values! {
            enabled: enabled,
            updated_at: now,
        })
        .await?;

        Ok(Turned::Changed)
    })
    .await
}

pub async fn installed_switch(key: ModuleKey) -> laravel::Result<Option<Switch>> {
    let installed = laravel::resolve::<Installed>().await?;
    if !installed.modules.iter().any(|module| module.key == key) {
        return Ok(None);
    }

    let enabled: Option<bool> = db::table("modules")
        .use_write_connection()
        .filter(col("key").eq(key.as_str()))
        .value("enabled")
        .await?;

    Ok(Some(Switch::of(enabled)))
}

pub async fn switch_among(key: ModuleKey, on: &[ModuleKey]) -> laravel::Result<Option<Switch>> {
    let installed = laravel::resolve::<Installed>().await?;
    if !installed.modules.iter().any(|module| module.key == key) {
        return Ok(None);
    }

    Ok(Some(Switch::of(Some(on.contains(&key)))))
}

async fn switch_checked(key: ModuleKey) -> laravel::Result<Switch> {
    Ok(installed_switch(key).await?.unwrap_or(Switch::Off))
}

pub async fn is_on(key: ModuleKey) -> bool {
    match switch_checked(key).await {
        Ok(switch) => switch.is_enabled(),
        Err(error) => {
            tracing::error!(%error, module = key.as_str(), "OS could not read whether a module is on");
            false
        }
    }
}

pub(crate) async fn is_on_locked(key: ModuleKey) -> laravel::Result<bool> {
    let installed = laravel::resolve::<Installed>().await?;
    if !installed.modules.iter().any(|module| module.key == key) {
        return Ok(false);
    }

    let enabled: Option<bool> = db::table("modules")
        .use_write_connection()
        .filter(col("key").eq(key.as_str()))
        .shared_lock()
        .value("enabled")
        .await?;

    Ok(Switch::of(enabled).is_enabled())
}

pub async fn running_attempts(key: ModuleKey) -> laravel::Result<u64> {
    let catalog = crate::capabilities::catalog().await?;
    let capabilities: Vec<String> = catalog
        .all()
        .iter()
        .filter(|capability| capability.owner() == Owner::Module(key))
        .map(|capability| capability.key().as_str().to_owned())
        .collect();
    if capabilities.is_empty() {
        return Ok(0);
    }

    let recent = laravel::now().timestamp().as_second() - STILL_RUNNING_SECONDS;
    let since = Timestamp::from_second(recent).unwrap_or_else(|_| laravel::now().timestamp());
    AuditEntry::query()
        .filter(
            AuditEntry::outcome.is_null()
                & AuditEntry::capability.is_in(capabilities)
                & AuditEntry::started_at.gt(since),
        )
        .count()
        .await
}

#[laravel::queue::middleware]
pub async fn while_on(
    attempt: &laravel::queue::Attempt,
    next: laravel::queue::Next,
    key: ModuleKey,
) -> laravel::Result<()> {
    if !is_on(key).await {
        attempt.delete();
        return Ok(());
    }

    next.run().await
}

pub(crate) async fn availability_locked(owner: Owner) -> laravel::Result<Availability> {
    let Owner::Module(key) = owner else {
        return Ok(Availability::Core);
    };

    let enabled: Option<bool> = db::table("modules")
        .filter(col("key").eq(key.as_str()))
        .shared_lock()
        .value("enabled")
        .await?;

    Ok(Availability::Module(Switch::of(enabled)))
}

pub async fn on_keys() -> laravel::Result<Vec<ModuleKey>> {
    let installed = laravel::resolve::<Installed>().await?;
    let enabled: Vec<String> = db::table("modules")
        .use_write_connection()
        .filter(col("enabled").eq(true))
        .pluck("key")
        .await?;

    Ok(installed
        .modules
        .iter()
        .map(|module| module.key)
        .filter(|key| enabled.iter().any(|enabled| enabled == key.as_str()))
        .collect())
}

#[laravel::http::middleware]
async fn reads_only(request: Request, next: laravel::http::Next) -> laravel::Result<Response> {
    if !matches!(*request.method(), Method::GET | Method::HEAD) {
        return Err(laravel::abort(405));
    }

    Ok(next.run(request).await)
}

#[laravel::http::middleware]
async fn writes_while_on(request: Request, next: laravel::http::Next, module: Named) -> laravel::Result<Response> {
    match switch_checked(module.key).await {
        Ok(Switch::On) => Ok(next.run(request).await),
        Ok(Switch::Off) => Err(laravel::abort_with(
            409,
            format!(
                "{} is turned off on this OS right now, so nothing was changed. Your data is kept, and you can still read it.",
                module.name
            ),
        )),
        Err(error) => {
            tracing::error!(%error, module = module.key.as_str(), "OS could not check whether a module is on");
            Err(laravel::abort_with(
                503,
                format!(
                    "OS couldn't check whether {} is turned on right now, so nothing was changed. Try again later.",
                    module.name
                ),
            ))
        }
    }
}

fn requested_keys(config: &Config) -> Vec<String> {
    config
        .section::<InstalledModules>()
        .keys
        .iter()
        .map(|key| key.trim().to_owned())
        .filter(|key| !key.is_empty())
        .collect()
}

fn unknown_module(requested: &str, shipped: &[Module]) -> String {
    let names: Vec<&str> = shipped.iter().map(|module| module.key.as_str()).collect();
    if names.is_empty() {
        return format!("MODULES names `{requested}`, but this OS ships no modules");
    }

    format!(
        "MODULES names `{requested}`, which this OS doesn't ship; shipped modules: {}",
        names.join(", ")
    )
}
