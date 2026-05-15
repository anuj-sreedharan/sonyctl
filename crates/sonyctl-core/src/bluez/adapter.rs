//! Adapter-level helpers. Most adapter facts are populated from
//! `BluezClient::enrich`'s ObjectManager pass; this module exists for the
//! few cases where a direct property read is cheaper than a full walk.

#[allow(unused)]
use crate::bluez::proxies::Adapter1Proxy;
