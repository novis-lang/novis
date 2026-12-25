//! Each fuzz target's check, as one function that takes the target's input
//! bytes and panics where a property fails.
//!
//! The targets under `fuzz/fuzz_targets/` are one line each, a call to the
//! function here of the same name. This crate's own test replays every saved
//! input under `fuzz/seeds/<target>/` through the same function, so the inputs
//! a search found are checked by plain `cargo test` on every platform, and a
//! search runs only when somebody starts one (`bun nv fuzz <target>`).
//!
//! Each check holds safety properties: no panic on any input, and the
//! invariants a reader of outside bytes promises about what it gives. One
//! target stays out: `markdown_comrak` compares two engines' renderings, and
//! is a target to run by hand.
//!
//! The crate holds no `unsafe`. A check that calls a `Core` member owns each
//! value the call returns through `nvs_stdlib::fuzz::Owned`, which releases it.

mod ast;
mod browser_keys;
mod certificate;
mod checked_texts;
mod compile;
mod conditional;
mod cookie;
mod csv;
mod decompress;
mod event_stream;
mod form_fields;
mod formulas;
mod ftp_listing;
mod ftp_reply;
mod html;
mod hyper_head;
mod image_path;
mod imap;
mod in_place;
mod json;
mod json_reader;
mod jwe;
mod jwt;
mod ldap;
mod lex;
mod mail_parse;
mod mail_replies;
mod markdown;
mod markdown_from_html;
mod multipart;
mod mysql;
mod parse;
mod pdf_read;
mod postgres;
mod prefix;
mod programs;
mod proxy_headers;
mod redis;
mod regex;
mod reply_body;
mod reply_head;
mod request_head;
mod runtime_ops;
mod serialize;
mod sftp_message;
mod socket_handshake;
mod spreadsheet;
mod ssh_packet;
mod tds;
mod texts;
mod uri;
mod xml;
mod zip_read;

#[cfg(test)]
mod tests;

pub use ast::ast;
pub use browser_keys::browser_keys;
pub use certificate::certificate;
pub use checked_texts::checked_texts;
pub use compile::{Compiled, compile, compile_source};
pub use conditional::conditional;
pub use cookie::cookie;
pub use csv::csv;
pub use decompress::decompress;
pub use event_stream::event_stream;
pub use form_fields::form_fields;
pub use formulas::formulas;
pub use ftp_listing::ftp_listing;
pub use ftp_reply::ftp_reply;
pub use html::html;
pub use hyper_head::hyper_head;
pub use image_path::image_path;
pub use imap::imap;
pub use in_place::in_place;
pub use json::json;
pub use json_reader::json_reader;
pub use jwe::jwe;
pub use jwt::jwt;
pub use ldap::ldap;
pub use lex::lex;
pub use mail_parse::mail_parse;
pub use mail_replies::mail_replies;
pub use markdown::markdown;
pub use markdown_from_html::markdown_from_html;
pub use multipart::multipart;
pub use mysql::mysql;
pub use parse::parse;
pub use pdf_read::pdf_read;
pub use postgres::postgres;
pub use prefix::prefix;
pub use programs::{Edit, Project, agrees, program, programs};
pub use proxy_headers::proxy_headers;
pub use redis::redis;
pub use regex::regex;
pub use reply_body::reply_body;
pub use reply_head::reply_head;
pub use request_head::request_head;
pub use runtime_ops::{runtime_arrays, runtime_objects, runtime_strings};
pub use serialize::serialize;
pub use sftp_message::sftp_message;
pub use socket_handshake::socket_handshake;
pub use spreadsheet::spreadsheet;
pub use ssh_packet::ssh_packet;
pub use tds::tds;
pub use texts::texts;
pub use uri::uri;
pub use xml::xml;
pub use zip_read::zip_read;
