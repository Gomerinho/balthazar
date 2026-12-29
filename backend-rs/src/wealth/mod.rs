//! Goals, savings, peer loans, real estate, SCPI and dividends (track T4).

pub mod dividends;
pub mod goals;
pub mod peer_loans;
pub mod real_estate;
pub mod savings;
pub mod scpi;
pub mod validation;

use crate::http::routes::Routes;

pub fn register(routes: &mut Routes) {
    goals::register(routes);
    savings::register(routes);
    peer_loans::register(routes);
    real_estate::register(routes);
    scpi::register(routes);
    dividends::register(routes);
}
