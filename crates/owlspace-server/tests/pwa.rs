#[allow(dead_code)] // The PWA cases use only the PostgreSQL setup from this shared fixture.
#[path = "integration/common/mod.rs"]
mod common;

#[path = "integration/pwa.rs"]
mod pwa;
