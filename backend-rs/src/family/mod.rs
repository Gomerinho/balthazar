//! Family members and the family view.

pub mod members;
pub mod sharing;
pub mod username;
pub mod view;

use crate::http::routes::Routes;

pub fn register(routes: &mut Routes) {
    members::register(routes);
    sharing::register(routes);
    view::register(routes);
}
