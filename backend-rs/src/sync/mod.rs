//! Enable Banking, exchanges, wallets, IBKR, SimpleFIN, Wise, Louve, Finary sync (track T5).

pub mod enable_banking;
pub mod exchanges;
pub mod finary;
pub mod ibkr;
pub mod louve;
pub mod member_sync;
pub mod simplefin;
pub mod wallets;
pub mod wise;
pub mod yomoni;

use crate::db::Db;
use crate::http::routes::Routes;

pub fn register(routes: &mut Routes) {
    enable_banking::register(routes);
    exchanges::register(routes);
    wallets::register(routes);
    ibkr::register(routes);
    simplefin::register(routes);
    wise::register(routes);
    yomoni::register(routes);
    louve::register(routes);
    finary::register(routes);
}

/// The sync module's own state, held by AppState as state.sync.
pub struct SyncHooks {
    pub finary: finary::Hooks,
    pub exchanges: exchanges::Hooks,
    pub ibkr: ibkr::Hooks,
    pub wallets: wallets::Hooks,
    pub simplefin: simplefin::Hooks,
    pub enable_banking: enable_banking::Hooks,
    pub louve: louve::Hooks,
    pub wise: wise::Hooks,
    pub yomoni: yomoni::Hooks,
}

impl SyncHooks {
    pub fn new(db: Db) -> Self {
        Self {
            finary: finary::Hooks::new(),
            exchanges: exchanges::Hooks::new(),
            ibkr: ibkr::Hooks::default(),
            wallets: wallets::Hooks::new(),
            simplefin: simplefin::Hooks::new(),
            enable_banking: enable_banking::Hooks::new(),
            louve: louve::Hooks::new(db),
            wise: wise::Hooks::new(),
            yomoni: yomoni::Hooks::new(),
        }
    }
}
