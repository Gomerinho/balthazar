//! What a module registers its routes and its anonymous matchers with. The list of modules that
//! register is in `crate::routes`, above this one.

use axum::Router;
use axum::handler::Handler;
use axum::routing::{MethodFilter, on};
use http::Method;

use crate::AppState;

/// A route anyone may call, in Spring's pattern syntax: * is one path segment, ** any rest.
#[derive(Debug, Clone)]
pub struct PermitRule {
    pub method: Option<Method>,
    pub pattern: String,
}

impl PermitRule {
    pub fn matches(&self, method: &Method, path: &str) -> bool {
        self.method.as_ref().is_none_or(|m| m == method) && pattern_matches(&self.pattern, path)
    }
}

pub fn pattern_matches(pattern: &str, path: &str) -> bool {
    let pattern: Vec<&str> = pattern.trim_start_matches('/').split('/').collect();
    let path: Vec<&str> = path.trim_start_matches('/').split('/').collect();
    fn walk(p: &[&str], s: &[&str]) -> bool {
        match (p.first(), s.first()) {
            (None, None) => true,
            (Some(&"**"), _) => p.len() == 1 || (0..=s.len()).any(|i| walk(&p[1..], &s[i..])),
            (Some(&"*"), Some(seg)) => !seg.is_empty() && walk(&p[1..], &s[1..]),
            (Some(a), Some(b)) => a == b && walk(&p[1..], &s[1..]),
            _ => false,
        }
    }
    walk(&pattern, &path)
}

#[derive(Default)]
pub struct Routes {
    router: Router<AppState>,
    list: Vec<(Method, String)>,
    permits: Vec<PermitRule>,
}

impl Routes {
    /// Lets anonymous requests through the security chain, as a Spring permitAll matcher:
    /// * matches one path segment, ** the rest. None matches every method.
    pub fn permit_all(&mut self, method: Option<Method>, pattern: &str) -> &mut Self {
        self.permits.push(PermitRule {
            method,
            pattern: pattern.to_owned(),
        });
        self
    }

    /// Registers a handler. Paths use the Spring syntax, which axum 0.8 shares: /api/x/{id}.
    pub fn route<H, T>(&mut self, method: Method, path: &str, handler: H) -> &mut Self
    where
        H: Handler<T, AppState>,
        T: 'static,
    {
        let filter = MethodFilter::try_from(method.clone()).expect("a standard HTTP method");
        let router = std::mem::take(&mut self.router);
        self.router = router.route(path, on(filter, handler));
        self.list.push((method, path.to_owned()));
        self
    }

    pub fn get<H: Handler<T, AppState>, T: 'static>(
        &mut self,
        path: &str,
        handler: H,
    ) -> &mut Self {
        self.route(Method::GET, path, handler)
    }

    pub fn post<H: Handler<T, AppState>, T: 'static>(
        &mut self,
        path: &str,
        handler: H,
    ) -> &mut Self {
        self.route(Method::POST, path, handler)
    }

    pub fn put<H: Handler<T, AppState>, T: 'static>(
        &mut self,
        path: &str,
        handler: H,
    ) -> &mut Self {
        self.route(Method::PUT, path, handler)
    }

    pub fn patch<H: Handler<T, AppState>, T: 'static>(
        &mut self,
        path: &str,
        handler: H,
    ) -> &mut Self {
        self.route(Method::PATCH, path, handler)
    }

    pub fn delete<H: Handler<T, AppState>, T: 'static>(
        &mut self,
        path: &str,
        handler: H,
    ) -> &mut Self {
        self.route(Method::DELETE, path, handler)
    }

    pub fn into_parts(self) -> (Router<AppState>, Vec<PermitRule>) {
        (self.router, self.permits)
    }
}
