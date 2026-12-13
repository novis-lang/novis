//! Why a TLS handshake failed, as one [`Diagnosis`] for every outbound client.
//!
//! `rule:security/a-failed-tls-connection-names-its-fix` says what every failed connection tells
//! its reader. This module decides the cause, and `nvs-stdlib`'s `tls_fix` words it against the
//! block or the program that made the call. Nothing here writes a sentence a user reads.
//!
//! # Where each cause is found
//!
//! - **The chain the server sent.** `rustls` reports a chain no anchor vouches for as
//!   `UnknownIssuer`, whatever the reason. [`Diagnosing`] wraps every verifier this crate builds,
//!   and only when the inner verifier returns that error does it read the leaf and the
//!   intermediates it was given. A leaf that is its own issuer is [`Diagnosis::SelfSigned`]. A leaf
//!   sent without an intermediate is [`Diagnosis::MissingIntermediate`]. Anything else is
//!   [`Diagnosis::UntrustedCa`], named by the issuer at the top of the chain the server sent. A
//!   self-signed leaf that shares its name with a trusted anchor reaches the wrapper as
//!   `BadSignature`, and is [`Diagnosis::SelfSigned`] too.
//! - **The pin.** `PresentedKey` returns [`Diagnosis::PinMismatch`] with the presented
//!   `sha256//` hash. That hash is of a public key the server sends to everyone.
//! - **The client certificate.** Every configuration with no identity shares one [`Recording`]
//!   resolver, because `rustls` resumes a session only under the resolver that stored it. It
//!   sends no certificate and sets a thread-local flag, and `upgraded` drives the handshake over a
//!   [`Watching`] stream that collects the flag for its own connection. An alert or a close after
//!   that ask is
//!   [`Diagnosis::ClientCertificateRequired`]. In TLS 1.3 the server's alert arrives on the first
//!   read after the handshake, so `NvsTls`'s first failed read is diagnosed too.
//! - **A server that did not start TLS.** A protocol that starts in plain text asks the server to
//!   start TLS, and no handshake runs when it does not. The driver that asked returns
//!   [`not_offered`] with the [`Upgrade`] the server answered, so the same [`diagnosis`] reads it.
//! - **Everything else** is read off the `rustls` error or the socket's error kind by
//!   [`of_io`]. The version floor comes from the configuration the handshake ran under.
//!
//! The carrier is [`Diagnosed`]: inside a `CertificateError::Other` from the verifier, and inside
//! the `io::Error` `upgraded` returns. The `io::Error`'s text is the text it had before, so every
//! message that printed the error prints the same words. The kind of the `io::Error` is kept.
//!
//! One thing does change on the wire. For the causes the verifier wraps, the alert this client
//! sends the server is `certificate_unknown`, where `rustls` sent `unknown_ca` for an unknown
//! issuer, `access_denied` for a failed pin and `decrypt_error` for a self-signed leaf reported as
//! a bad signature. The verdict is unchanged, and
//! `tls_diagnosis_wrapper_changes_no_verdict` holds it.
//!
//! # The `rustls` version guard
//!
//! Every `rustls` error enum is `#[non_exhaustive]`, so the matches below end in
//! [`Diagnosis::Other`]. `tls_diagnosis_was_reviewed_against_the_locked_rustls` asserts the
//! locked `rustls` version is `REVIEWED_RUSTLS` in its tests. The session that updates `rustls` reads the new
//! variants into the matches and moves that constant.
//!
//! # What it costs
//!
//! A successful handshake pays one call through [`Diagnosing`], and two thread-local writes per
//! stream call while it runs. It allocates nothing for the client certificate. A failed
//! handshake pays one parse of the leaf it already received and one formatted string. Nothing is
//! cached and nothing grows with traffic.

use std::cell::Cell;
use std::fmt;
use std::io;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use rustls::client::ResolvesClientCert;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{
    AlertDescription, CertificateError, DigitallySignedStruct, DistinguishedName, OtherError,
    PeerIncompatible, SignatureScheme,
};
use x509_parser::prelude::{FromDer, X509Certificate};

/// Why a TLS handshake failed: one cause, with the values a reader can check.
///
/// `nvs-stdlib`'s `tls_fix` words each one for the block or the program that made the call. A
/// driver whose error type is a plain value keeps this beside its message, because only the layer
/// that knows the block's name can say which setting fixes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Diagnosis {
    /// No trust anchor vouches for the chain the server sent. `issuer` is the issuer at the top of
    /// that chain, written as [`super::Leaf::subject`] writes a name, where it could be read.
    UntrustedCa {
        /// The CA the chain ends at.
        issuer: Option<String>,
    },
    /// The server's certificate is its own issuer, and no anchor is that certificate.
    SelfSigned {
        /// The certificate's subject.
        subject: String,
    },
    /// The server sent only its own certificate, and no anchor issued it.
    ///
    /// Usually the server's operator left out the intermediate CA certificate. A private CA that
    /// signs server certificates directly looks the same from here, so the wording names the trust
    /// setting second.
    MissingIntermediate {
        /// The leaf's issuer, which is the certificate the server did not send.
        issuer: String,
    },
    /// The certificate is for these names, and not for the one connected to. Each is a DNS name or
    /// an IP address as text, and the list is empty where `rustls` gave no names.
    OtherName(Vec<String>),
    /// The certificate's `notAfter` is before this host's clock.
    Expired {
        /// When the certificate stopped being valid.
        not_after: Option<SystemTime>,
        /// This host's clock when the certificate was checked.
        now: Option<SystemTime>,
    },
    /// The certificate's `notBefore` is after this host's clock.
    NotYetValid {
        /// When the certificate starts being valid.
        not_before: Option<SystemTime>,
        /// This host's clock when the certificate was checked.
        now: Option<SystemTime>,
    },
    /// The certificate was revoked.
    Revoked,
    /// The certificate cannot be used, for the reason [`Flaw`] names.
    BadCertificate(Flaw),
    /// The server's public key is not one of the pinned keys. `presented` is its `sha256//` hash.
    PinMismatch {
        /// The pin of the key the server presented.
        presented: String,
    },
    /// The peer answered with bytes that are not TLS.
    NotTls,
    /// The peer closed the connection during the handshake.
    ClosedDuringHandshake,
    /// The handshake did not finish before the connection's deadline.
    TimedOut,
    /// The server and this host share no TLS version. `floor` is the lowest version this host
    /// offered, `"1.2"` or `"1.3"`.
    VersionNotAccepted {
        /// The version floor the handshake ran under.
        floor: &'static str,
    },
    /// The server and this host share no cipher suite, key exchange or signature scheme.
    NoCommonCipher,
    /// The server asked for a client certificate, this host sent none, and the server ended the
    /// handshake.
    ClientCertificateRequired,
    /// The connection started in plain text, and the server did not start TLS when it was asked.
    /// No handshake ran. [`not_offered`] carries it from a driver to the layer that words it.
    NotOffered(Upgrade),
    /// A failure none of the causes above names, with the text `rustls` or the socket gave.
    Other(String),
}

/// How a server that did not start TLS answered the request for it, by protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Upgrade {
    /// SMTP: the server's `EHLO` reply does not list `STARTTLS`.
    Smtp,
    /// IMAP: the server's capabilities do not list `STARTTLS`.
    Imap,
    /// FTP: the server answered `AUTH TLS` with this reply, its code and its text.
    Ftp {
        /// The server's reply.
        reply: String,
    },
    /// LDAP: the server answered the StartTLS request with this result.
    Ldap {
        /// The server's result code and message.
        reply: String,
    },
    /// PostgreSQL: the server answered the `SSLRequest` with `N`, so it has no TLS turned on.
    PostgresOff,
    /// PostgreSQL: the server answered the `SSLRequest` with an error message.
    PostgresError,
    /// PostgreSQL: the server answered the `SSLRequest` with a byte that is neither `S` nor `N`.
    PostgresByte(u8),
    /// MySQL or MariaDB: the server's greeting does not offer `CLIENT_SSL`. `missing` names, in
    /// words, every capability this host needs and the greeting did not offer.
    MySql {
        /// The missing capabilities, TLS among them.
        missing: Vec<&'static str>,
    },
    /// SQL Server: the server's `PRELOGIN` answer has this encryption byte, which is not "on" or
    /// "required".
    SqlServer {
        /// The encryption byte the server sent.
        encryption: u8,
    },
}

/// The error a driver returns when the server did not start TLS, carrying
/// [`Diagnosis::NotOffered`] for [`diagnosis`] to read back. `shown` is the error's text.
#[must_use]
pub fn not_offered(kind: io::ErrorKind, upgrade: Upgrade, shown: impl Into<String>) -> io::Error {
    io::Error::new(
        kind,
        Diagnosed {
            diagnosis: Diagnosis::NotOffered(upgrade),
            shown: shown.into(),
        },
    )
}

/// What is wrong with a certificate that [`Diagnosis::BadCertificate`] names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flaw {
    /// Its signature does not verify.
    Signature,
    /// It is signed with an algorithm this host does not accept.
    Algorithm,
    /// It cannot be read.
    Encoding,
    /// It is not allowed for a TLS server.
    Purpose,
    /// It has a critical extension this host does not know.
    CriticalExtension,
}

/// The [`Diagnosis`] of a failed TLS connection's error, or `None` for an error that did not come
/// from a TLS handshake, a TLS session or [`not_offered`].
#[must_use]
pub fn diagnosis(why: &io::Error) -> Option<Diagnosis> {
    let inner = why.get_ref()?;
    if let Some(diagnosed) = inner.downcast_ref::<Diagnosed>() {
        return Some(diagnosed.diagnosis.clone());
    }
    inner
        .downcast_ref::<rustls::Error>()
        .map(|error| of_rustls(error, Context::default()))
}

/// What a handshake knew besides its error: whether the server asked for a client certificate,
/// and the version floor it ran under.
#[derive(Debug, Clone, Copy)]
pub(super) struct Context {
    /// Whether the server sent a certificate request that this host answered with nothing.
    pub(super) asked: bool,
    /// The lowest version this host offered.
    pub(super) floor: &'static str,
}

impl Default for Context {
    fn default() -> Self {
        Self {
            asked: false,
            floor: "1.2",
        }
    }
}

/// A [`Diagnosis`], and the text of the error it was read from.
#[derive(Debug)]
pub(super) struct Diagnosed {
    diagnosis: Diagnosis,
    shown: String,
}

impl fmt::Display for Diagnosed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.shown)
    }
}

impl std::error::Error for Diagnosed {}

/// A failed handshake's error, carrying its [`Diagnosis`]. The kind and the text stay the same.
pub(super) fn diagnosed(why: io::Error, context: Context) -> io::Error {
    let diagnosis = of_io(&why, context);
    io::Error::new(
        why.kind(),
        Diagnosed {
            diagnosis,
            shown: shown(&why),
        },
    )
}

/// The text of `why`. A certificate error the verifier wrapped is shown as `rustls` showed it
/// before the wrapping, because `rustls` prints a `CertificateError::Other` through `Debug`.
fn shown(why: &io::Error) -> String {
    let carried = why
        .get_ref()
        .and_then(|inner| inner.downcast_ref::<rustls::Error>())
        .and_then(|error| match error {
            rustls::Error::InvalidCertificate(CertificateError::Other(OtherError(inner))) => {
                inner.downcast_ref::<Diagnosed>()
            }
            _ => None,
        });
    match carried {
        Some(diagnosed) => format!("invalid peer certificate: {}", diagnosed.shown),
        None => why.to_string(),
    }
}

/// The first failed read after a handshake: diagnosed as
/// [`Diagnosis::ClientCertificateRequired`] where it is one, and returned unchanged otherwise.
pub(super) fn first_read_failed(why: io::Error, asked: bool) -> io::Error {
    let context = Context {
        asked,
        ..Context::default()
    };
    if of_io(&why, context) == Diagnosis::ClientCertificateRequired {
        diagnosed(why, context)
    } else {
        why
    }
}

/// The cause of `why`, a handshake's or a session's error.
fn of_io(why: &io::Error, context: Context) -> Diagnosis {
    let inner = why.get_ref();
    if let Some(diagnosed) = inner.and_then(|inner| inner.downcast_ref::<Diagnosed>()) {
        return diagnosed.diagnosis.clone();
    }
    if let Some(error) = inner.and_then(|inner| inner.downcast_ref::<rustls::Error>()) {
        return of_rustls(error, context);
    }
    match why.kind() {
        io::ErrorKind::TimedOut => Diagnosis::TimedOut,
        io::ErrorKind::UnexpectedEof
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::ConnectionAborted
        | io::ErrorKind::BrokenPipe
            if context.asked =>
        {
            Diagnosis::ClientCertificateRequired
        }
        io::ErrorKind::UnexpectedEof
        | io::ErrorKind::ConnectionReset
        | io::ErrorKind::ConnectionAborted
        | io::ErrorKind::BrokenPipe => Diagnosis::ClosedDuringHandshake,
        _ => Diagnosis::Other(why.to_string()),
    }
}

/// The cause of one `rustls` error.
fn of_rustls(error: &rustls::Error, context: Context) -> Diagnosis {
    match error {
        rustls::Error::InvalidCertificate(certificate) => of_certificate(certificate),
        rustls::Error::InvalidMessage(_) => Diagnosis::NotTls,
        rustls::Error::AlertReceived(_) if context.asked => Diagnosis::ClientCertificateRequired,
        rustls::Error::AlertReceived(alert) => match alert {
            AlertDescription::CertificateRequired => Diagnosis::ClientCertificateRequired,
            AlertDescription::ProtocolVersion => Diagnosis::VersionNotAccepted {
                floor: context.floor,
            },
            AlertDescription::HandshakeFailure | AlertDescription::InsufficientSecurity => {
                Diagnosis::NoCommonCipher
            }
            AlertDescription::CloseNotify => Diagnosis::ClosedDuringHandshake,
            _ => Diagnosis::Other(error.to_string()),
        },
        rustls::Error::PeerIncompatible(incompatible) => match incompatible {
            PeerIncompatible::ServerDoesNotSupportTls12Or13
            | PeerIncompatible::ServerTlsVersionIsDisabledByOurConfig
            | PeerIncompatible::SupportedVersionsExtensionRequired
            | PeerIncompatible::Tls12NotOffered
            | PeerIncompatible::Tls12NotOfferedOrEnabled => Diagnosis::VersionNotAccepted {
                floor: context.floor,
            },
            PeerIncompatible::NoCipherSuitesInCommon
            | PeerIncompatible::NoKxGroupsInCommon
            | PeerIncompatible::NoSignatureSchemesInCommon
            | PeerIncompatible::NoCertificateRequestSignatureSchemesInCommon => {
                Diagnosis::NoCommonCipher
            }
            _ => Diagnosis::Other(error.to_string()),
        },
        _ => Diagnosis::Other(error.to_string()),
    }
}

/// The cause of one certificate error. An unknown issuer the verifier could not read the chain
/// for is [`Diagnosis::UntrustedCa`] with no issuer.
fn of_certificate(error: &CertificateError) -> Diagnosis {
    match error {
        CertificateError::Other(OtherError(inner)) => {
            inner.downcast_ref::<Diagnosed>().map_or_else(
                || Diagnosis::Other(error.to_string()),
                |d| d.diagnosis.clone(),
            )
        }
        CertificateError::UnknownIssuer => Diagnosis::UntrustedCa { issuer: None },
        CertificateError::NotValidForName => Diagnosis::OtherName(Vec::new()),
        CertificateError::NotValidForNameContext { presented, .. } => Diagnosis::OtherName(
            presented
                .iter()
                .filter_map(|name| unwrapped(name))
                .collect(),
        ),
        CertificateError::Expired => Diagnosis::Expired {
            not_after: None,
            now: None,
        },
        CertificateError::ExpiredContext { time, not_after } => Diagnosis::Expired {
            not_after: Some(system_time(*not_after)),
            now: Some(system_time(*time)),
        },
        CertificateError::NotValidYet => Diagnosis::NotYetValid {
            not_before: None,
            now: None,
        },
        CertificateError::NotValidYetContext { time, not_before } => Diagnosis::NotYetValid {
            not_before: Some(system_time(*not_before)),
            now: Some(system_time(*time)),
        },
        CertificateError::Revoked => Diagnosis::Revoked,
        #[allow(deprecated)]
        CertificateError::BadSignature => Diagnosis::BadCertificate(Flaw::Signature),
        #[allow(deprecated)]
        CertificateError::UnsupportedSignatureAlgorithm
        | CertificateError::UnsupportedSignatureAlgorithmContext { .. }
        | CertificateError::UnsupportedSignatureAlgorithmForPublicKeyContext { .. } => {
            Diagnosis::BadCertificate(Flaw::Algorithm)
        }
        CertificateError::BadEncoding => Diagnosis::BadCertificate(Flaw::Encoding),
        CertificateError::InvalidPurpose | CertificateError::InvalidPurposeContext { .. } => {
            Diagnosis::BadCertificate(Flaw::Purpose)
        }
        CertificateError::UnhandledCriticalExtension => {
            Diagnosis::BadCertificate(Flaw::CriticalExtension)
        }
        _ => Diagnosis::Other(error.to_string()),
    }
}

/// `at` as a [`SystemTime`].
fn system_time(at: UnixTime) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(at.as_secs())
}

/// The name inside one entry of `rustls`'s presented list, which writes a DNS name as
/// `DnsName("a.example")` and an address as `IpAddress(192.0.2.1)`. `None` for every other kind
/// of name, because a caller cannot connect to it.
fn unwrapped(presented: &str) -> Option<String> {
    let inner = presented
        .strip_prefix("DnsName(")
        .or_else(|| presented.strip_prefix("IpAddress("))?
        .strip_suffix(')')?;
    Some(inner.trim_matches('"').to_owned())
}

/// A certificate error carrying `diagnosis`, shown as `shown` was.
fn carrying(diagnosis: Diagnosis, shown: &CertificateError) -> rustls::Error {
    rustls::Error::InvalidCertificate(CertificateError::Other(OtherError(Arc::new(Diagnosed {
        diagnosis,
        shown: shown.to_string(),
    }))))
}

/// The error a pin verifier returns for a server whose key hashes to `presented`.
pub(super) fn pin_mismatch(presented: &[u8; 32]) -> rustls::Error {
    carrying(
        Diagnosis::PinMismatch {
            presented: format!("sha256//{}", STANDARD.encode(presented)),
        },
        &CertificateError::ApplicationVerificationFailure,
    )
}

/// The cause of an unknown issuer, read from the chain the server sent, or `None` where the leaf
/// cannot be read.
fn unknown_issuer(
    end_entity: &CertificateDer<'_>,
    intermediates: &[CertificateDer<'_>],
) -> Option<Diagnosis> {
    if let Some(diagnosis) = self_signed(end_entity) {
        return Some(diagnosis);
    }
    let (_, leaf) = X509Certificate::from_der(end_entity.as_ref()).ok()?;
    let Some(top) = intermediates.last() else {
        return Some(Diagnosis::MissingIntermediate {
            issuer: super::written(leaf.issuer()),
        });
    };
    let issuer = X509Certificate::from_der(top.as_ref()).map_or_else(
        |_| super::written(leaf.issuer()),
        |(_, top)| super::written(top.issuer()),
    );
    Some(Diagnosis::UntrustedCa {
        issuer: Some(issuer),
    })
}

/// [`Diagnosis::SelfSigned`] for a leaf that is its own issuer, or `None`.
///
/// A self-signed leaf whose name is also a trusted anchor's name reaches the verifier as a bad
/// signature: the anchor is found by name, and its key did not sign the leaf. That is still a
/// self-signed certificate nobody here trusts, and test tools give every such certificate the
/// same name.
fn self_signed(end_entity: &CertificateDer<'_>) -> Option<Diagnosis> {
    let (_, leaf) = X509Certificate::from_der(end_entity.as_ref()).ok()?;
    (leaf.subject().as_raw() == leaf.issuer().as_raw()).then(|| Diagnosis::SelfSigned {
        subject: super::written(leaf.subject()),
    })
}

/// `inner`, wrapped so a chain no anchor vouches for comes back with its cause.
pub(super) fn diagnosing(inner: Arc<dyn ServerCertVerifier>) -> Arc<dyn ServerCertVerifier> {
    Arc::new(Diagnosing { inner })
}

/// A verifier that delegates every call unchanged, and reads the chain only when the inner
/// verifier returned an unknown issuer.
#[derive(Debug)]
pub(super) struct Diagnosing {
    inner: Arc<dyn ServerCertVerifier>,
}

impl ServerCertVerifier for Diagnosing {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        match self.inner.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        ) {
            Err(rustls::Error::InvalidCertificate(CertificateError::UnknownIssuer)) => {
                let shown = CertificateError::UnknownIssuer;
                Err(match unknown_issuer(end_entity, intermediates) {
                    Some(diagnosis) => carrying(diagnosis, &shown),
                    None => rustls::Error::InvalidCertificate(shown),
                })
            }
            Err(rustls::Error::InvalidCertificate(CertificateError::BadSignature)) => {
                let shown = CertificateError::BadSignature;
                Err(match self_signed(end_entity) {
                    Some(diagnosis) => carrying(diagnosis, &shown),
                    None => rustls::Error::InvalidCertificate(shown),
                })
            }
            other => other,
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        self.inner.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.inner.supported_verify_schemes()
    }

    fn requires_raw_public_keys(&self) -> bool {
        self.inner.requires_raw_public_keys()
    }

    fn root_hint_subjects(&self) -> Option<&[DistinguishedName]> {
        self.inner.root_hint_subjects()
    }
}

thread_local! {
    /// Whether [`Recording::resolve`] ran since the last [`Watching`] call on this thread.
    static ASKED: Cell<bool> = const { Cell::new(false) };
}

/// The process's one client-certificate resolver for a configuration that presents no identity:
/// it sends no certificate, and sets [`ASKED`].
///
/// **It is one value for the process, because `rustls` resumes a session only under the
/// resolver that stored it** (it compares the two `Arc`s). A resolver per connection made every
/// outbound connection a full handshake, and an FTPS data connection was refused by a server
/// that requires the control connection's session.
#[derive(Debug)]
pub(super) struct Recording;

/// The [`Recording`] every configuration with no identity shares.
pub(super) fn recording() -> Arc<dyn ResolvesClientCert> {
    static ONE: std::sync::LazyLock<Arc<Recording>> =
        std::sync::LazyLock::new(|| Arc::new(Recording));
    Arc::clone(&*ONE) as _
}

/// Whether `resolver` is the shared [`Recording`].
pub(super) fn is_recording(resolver: &Arc<dyn ResolvesClientCert>) -> bool {
    Arc::ptr_eq(resolver, &recording())
}

/// The stream of one handshake, which collects whether this handshake's server asked for a
/// client certificate.
///
/// `rustls` calls the resolver inside `process_new_packets`, which does no I/O. Every call into
/// this stream first collects [`ASKED`] and clears it after the inner call returns, because the
/// inner call may switch to another coroutine on this thread. So [`ASKED`] is only set between
/// two calls by this handshake's own packets.
pub(super) struct Watching<'a, T> {
    inner: &'a mut T,
    asked: bool,
}

impl<'a, T> Watching<'a, T> {
    pub(super) fn new(inner: &'a mut T) -> Self {
        ASKED.set(false);
        Self {
            inner,
            asked: false,
        }
    }

    fn collect(&mut self) {
        self.asked |= ASKED.replace(false);
    }

    /// Whether the server asked for a client certificate. Read once `complete_io` returned.
    pub(super) fn asked(&mut self) -> bool {
        self.collect();
        self.asked
    }

    fn around<R>(&mut self, call: impl FnOnce(&mut T) -> R) -> R {
        self.collect();
        let result = call(self.inner);
        ASKED.set(false);
        result
    }
}

impl<T: io::Read> io::Read for Watching<'_, T> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.around(|inner| inner.read(buf))
    }
}

impl<T: io::Write> io::Write for Watching<'_, T> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.around(|inner| inner.write(buf))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.around(io::Write::flush)
    }
}

impl ResolvesClientCert for Recording {
    fn resolve(
        &self,
        _root_hint_subjects: &[&[u8]],
        _sigschemes: &[SignatureScheme],
    ) -> Option<Arc<rustls::sign::CertifiedKey>> {
        ASKED.set(true);
        None
    }

    fn has_certs(&self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpListener};
    use std::sync::Arc;
    use std::thread::JoinHandle;
    use std::time::{Duration, Instant};

    use rcgen::{BasicConstraints, CertificateParams, IsCa, Issuer, KeyPair, KeyUsagePurpose};
    use rustls::RootCertStore;
    use rustls::client::WebPkiServerVerifier;
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
    use sha2::{Digest, Sha256};

    use super::super::{ClientConfig, PresentedKey, config_over, floored, provider, upgraded};
    use super::*;
    use crate::net::NvsTcp;

    /// The `rustls` version whose error variants the matches above were read against.
    const REVIEWED_RUSTLS: &str = "0.23.48";

    /// A certificate and the key that signs with it.
    struct Issued {
        der: CertificateDer<'static>,
        key: KeyPair,
        params: CertificateParams,
    }

    impl Issued {
        fn private(&self) -> PrivateKeyDer<'static> {
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(self.key.serialize_der()))
        }

        fn issuer(&self) -> Issuer<'_, &KeyPair> {
            Issuer::from_params(&self.params, &self.key)
        }

        fn pin(&self) -> String {
            use rcgen::PublicKeyData as _;
            format!(
                "sha256//{}",
                STANDARD.encode(Sha256::digest(self.key.subject_public_key_info()))
            )
        }
    }

    /// A CA certificate named `name`, signed by `by` or by itself.
    fn authority(name: &str, by: Option<&Issued>) -> Issued {
        let mut params = CertificateParams::new(Vec::<String>::new()).expect("the CA params");
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, name);
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a CA key");
        let cert = match by {
            Some(parent) => params.signed_by(&key, &parent.issuer()),
            None => params.self_signed(&key),
        }
        .expect("the CA certificate");
        Issued {
            der: cert.der().clone(),
            key,
            params,
        }
    }

    /// A server certificate for `localhost`, signed by `by` or by itself, valid between the two
    /// dates `rcgen` writes as `(year, month, day)`.
    fn server(by: Option<&Issued>, from: (i32, u8, u8), until: (i32, u8, u8)) -> Issued {
        let mut params =
            CertificateParams::new(vec!["localhost".to_owned()]).expect("the leaf params");
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "localhost");
        params.not_before = rcgen::date_time_ymd(from.0, from.1, from.2);
        params.not_after = rcgen::date_time_ymd(until.0, until.1, until.2);
        let key = KeyPair::generate_for(&rcgen::PKCS_ECDSA_P256_SHA256).expect("a leaf key");
        let cert = match by {
            Some(parent) => params.signed_by(&key, &parent.issuer()),
            None => params.self_signed(&key),
        }
        .expect("the leaf certificate");
        Issued {
            der: cert.der().clone(),
            key,
            params,
        }
    }

    /// A server certificate valid from 2000 to 2999.
    fn valid(by: Option<&Issued>) -> Issued {
        server(by, (2000, 1, 1), (2999, 1, 1))
    }

    /// The roots that trust exactly `anchors`.
    fn roots(anchors: &[&Issued]) -> RootCertStore {
        let mut roots = RootCertStore::empty();
        for anchor in anchors {
            roots.add(anchor.der.clone()).expect("the anchor");
        }
        roots
    }

    /// A configuration that trusts exactly `anchors`, as a shipped one does.
    fn trusting(anchors: &[&Issued]) -> Arc<ClientConfig> {
        Arc::new(config_over(roots(anchors)))
    }

    /// A TLS server on loopback that sends `chain` and answers `pong\n` to `ping\n`.
    fn serving(config: rustls::ServerConfig) -> (SocketAddr, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener has an address");
        let handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().expect("the accept failed");
            let mut conn =
                rustls::ServerConnection::new(Arc::new(config)).expect("the server config");
            let mut tls = rustls::Stream::new(&mut conn, &mut sock);
            let mut heard = [0_u8; 5];
            if tls.read_exact(&mut heard).is_ok() {
                drop(tls.write_all(b"pong\n"));
                drop(tls.flush());
            }
        });
        (addr, handle)
    }

    /// A server configuration over `versions` that sends `chain` and asks for no client
    /// certificate.
    fn sending(
        chain: Vec<CertificateDer<'static>>,
        key: PrivateKeyDer<'static>,
        versions: &[&'static rustls::SupportedProtocolVersion],
    ) -> rustls::ServerConfig {
        rustls::ServerConfig::builder_with_provider(provider())
            .with_protocol_versions(versions)
            .expect("the versions")
            .with_no_client_auth()
            .with_single_cert(chain, key)
            .expect("the certificate and the key pair")
    }

    /// A plain TCP server that reads the client's first TLS record, writes `answer`, and closes.
    /// It reads until the client closes, so the client reads `answer` before any reset.
    fn answering(answer: &'static [u8]) -> (SocketAddr, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener has an address");
        let handle = std::thread::spawn(move || {
            let (mut sock, _) = listener.accept().expect("the accept failed");
            let mut head = [0_u8; 5];
            if sock.read_exact(&mut head).is_err() {
                return;
            }
            let mut body = vec![0_u8; usize::from(u16::from_be_bytes([head[3], head[4]]))];
            if sock.read_exact(&mut body).is_err() {
                return;
            }
            drop(sock.write_all(answer));
            drop(sock.shutdown(std::net::Shutdown::Write));
            let mut rest = Vec::new();
            drop(sock.read_to_end(&mut rest));
        });
        (addr, handle)
    }

    /// One `ping`/`pong` exchange against `addr` as `name`, under `config` and `floor`.
    fn exchange(
        addr: SocketAddr,
        name: &str,
        config: Arc<ClientConfig>,
        floor: &'static str,
    ) -> io::Result<String> {
        let sock = NvsTcp::connect(addr).expect("the connect failed");
        let mut tls = upgraded(sock, name, config, floor)?;
        tls.write_all(b"ping\n")?;
        tls.flush()?;
        let mut heard = [0_u8; 5];
        tls.read_exact(&mut heard)?;
        Ok(String::from_utf8_lossy(&heard).into_owned())
    }

    /// The diagnosis of an exchange that must fail, after the server thread ended.
    fn failed(
        addr: SocketAddr,
        server: JoinHandle<()>,
        name: &str,
        config: Arc<ClientConfig>,
        floor: &'static str,
    ) -> Diagnosis {
        let why = exchange(addr, name, config, floor).expect_err("the exchange succeeded");
        drop(server.join());
        diagnosis(&why).unwrap_or_else(|| panic!("no diagnosis for {why}"))
    }

    /// A server certificate signed by a CA this host does not trust, sent with that CA, is an
    /// untrusted CA named by the issuer at the top of the chain.
    #[test]
    fn tls_diagnosis_names_a_private_ca() {
        let root = authority("Shop Root", None);
        let intermediate = authority("Shop Issuing", Some(&root));
        let leaf = valid(Some(&intermediate));
        let other = authority("Other Root", None);
        let chain = vec![leaf.der.clone(), intermediate.der.clone()];
        let (addr, server) = serving(sending(chain, leaf.private(), rustls::ALL_VERSIONS));
        assert_eq!(
            failed(addr, server, "localhost", trusting(&[&other]), "1.2"),
            Diagnosis::UntrustedCa {
                issuer: Some("CN=Shop Root".to_owned())
            }
        );
    }

    /// A self-signed server certificate is told apart from a private CA.
    #[test]
    fn tls_diagnosis_names_a_self_signed_certificate() {
        let leaf = valid(None);
        let other = authority("Other Root", None);
        let (addr, server) = serving(sending(
            vec![leaf.der.clone()],
            leaf.private(),
            rustls::ALL_VERSIONS,
        ));
        assert_eq!(
            failed(addr, server, "localhost", trusting(&[&other]), "1.2"),
            Diagnosis::SelfSigned {
                subject: "CN=localhost".to_owned()
            }
        );
    }

    /// A server that sends its certificate without the intermediate is told apart from a CA
    /// this host does not trust, though it trusts the root.
    #[test]
    fn tls_diagnosis_names_a_missing_intermediate() {
        let root = authority("Shop Root", None);
        let intermediate = authority("Shop Issuing", Some(&root));
        let leaf = valid(Some(&intermediate));
        let (addr, server) = serving(sending(
            vec![leaf.der.clone()],
            leaf.private(),
            rustls::ALL_VERSIONS,
        ));
        assert_eq!(
            failed(addr, server, "localhost", trusting(&[&root]), "1.2"),
            Diagnosis::MissingIntermediate {
                issuer: "CN=Shop Issuing".to_owned()
            }
        );
    }

    /// A trusted certificate for `localhost`, reached as another name, lists the names it is for.
    #[test]
    fn tls_diagnosis_lists_the_names_of_a_certificate_for_another_name() {
        let root = authority("Shop Root", None);
        let leaf = valid(Some(&root));
        let (addr, server) = serving(sending(
            vec![leaf.der.clone()],
            leaf.private(),
            rustls::ALL_VERSIONS,
        ));
        assert_eq!(
            failed(addr, server, "other.example", trusting(&[&root]), "1.2"),
            Diagnosis::OtherName(vec!["localhost".to_owned()])
        );
    }

    /// The date a [`server`] date names, as a [`SystemTime`].
    fn date(year: i32, month: u8, day: u8) -> SystemTime {
        let at = rcgen::date_time_ymd(year, month, day);
        UNIX_EPOCH + Duration::from_secs(u64::try_from(at.unix_timestamp()).expect("after 1970"))
    }

    /// An expired certificate names its `notAfter` and this host's clock.
    #[test]
    fn tls_diagnosis_names_the_dates_of_an_expired_certificate() {
        let root = authority("Shop Root", None);
        let leaf = server(Some(&root), (2000, 1, 1), (2001, 1, 1));
        let (addr, server) = serving(sending(
            vec![leaf.der.clone()],
            leaf.private(),
            rustls::ALL_VERSIONS,
        ));
        let before = SystemTime::now();
        let Diagnosis::Expired { not_after, now } =
            failed(addr, server, "localhost", trusting(&[&root]), "1.2")
        else {
            panic!("an expired certificate was another cause");
        };
        assert_eq!(not_after, Some(date(2001, 1, 1)));
        let now = now.expect("the clock is named");
        assert!(
            now + Duration::from_secs(1) >= before,
            "the clock {now:?} is this host's"
        );
    }

    /// A certificate that is not valid yet names its `notBefore` and this host's clock.
    #[test]
    fn tls_diagnosis_names_the_dates_of_a_certificate_not_yet_valid() {
        let root = authority("Shop Root", None);
        let leaf = server(Some(&root), (2998, 1, 1), (2999, 1, 1));
        let (addr, server) = serving(sending(
            vec![leaf.der.clone()],
            leaf.private(),
            rustls::ALL_VERSIONS,
        ));
        let Diagnosis::NotYetValid { not_before, now } =
            failed(addr, server, "localhost", trusting(&[&root]), "1.2")
        else {
            panic!("a certificate not valid yet was another cause");
        };
        assert_eq!(not_before, Some(date(2998, 1, 1)));
        assert!(now.is_some(), "the clock is named");
    }

    /// A pinned key that is not the server's names the hash of the key the server presented.
    #[test]
    fn tls_diagnosis_prints_the_presented_pin() {
        let leaf = valid(None);
        let elsewhere = valid(None);
        let pinned = super::super::pinned_key(&elsewhere.pin()).expect("a pin");
        let verifier = diagnosing(Arc::new(PresentedKey {
            pinned: Some(vec![pinned]),
            provider: provider(),
        }));
        let config = Arc::new(
            super::super::versioned(None)
                .dangerous()
                .with_custom_certificate_verifier(verifier)
                .with_no_client_auth(),
        );
        let (addr, server) = serving(sending(
            vec![leaf.der.clone()],
            leaf.private(),
            rustls::ALL_VERSIONS,
        ));
        assert_eq!(
            failed(addr, server, "localhost", config, "1.2"),
            Diagnosis::PinMismatch {
                presented: leaf.pin()
            }
        );
    }

    /// A plaintext server that answers a handshake with an HTTP reply is not TLS.
    #[test]
    fn tls_diagnosis_names_a_plaintext_server() {
        let (addr, server) = answering(b"HTTP/1.1 400 Bad Request\r\n\r\n");
        assert_eq!(
            failed(addr, server, "localhost", trusting(&[]), "1.2"),
            Diagnosis::NotTls
        );
    }

    /// A server that closes during the handshake is a closed handshake.
    #[test]
    fn tls_diagnosis_names_a_server_that_closes_during_the_handshake() {
        let (addr, server) = answering(b"");
        assert_eq!(
            failed(addr, server, "localhost", trusting(&[]), "1.2"),
            Diagnosis::ClosedDuringHandshake
        );
    }

    /// A server that says nothing until the deadline is a timeout.
    #[test]
    fn tls_diagnosis_names_a_deadline() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("the OS refused a port");
        let addr = listener
            .local_addr()
            .expect("a bound listener has an address");
        let (done, wait) = crossbeam_channel::unbounded::<()>();
        let server = std::thread::spawn(move || {
            let (sock, _) = listener.accept().expect("the accept failed");
            let _ = wait.recv();
            drop(sock);
        });
        let mut sock = NvsTcp::connect(addr).expect("the connect failed");
        sock.set_deadline(Some(Instant::now() + Duration::from_millis(50)));
        let why = upgraded(sock, "localhost", trusting(&[]), "1.2")
            .expect_err("a mute server completed a handshake");
        let _ = done.send(());
        server.join().expect("the server thread panicked");
        assert_eq!(diagnosis(&why), Some(Diagnosis::TimedOut), "{why}");
        assert_eq!(why.kind(), io::ErrorKind::TimedOut, "the kind is kept");
    }

    /// A server that speaks only TLS 1.2, under a `1.3` floor, names the floor.
    #[test]
    fn tls_diagnosis_names_the_floor_a_tls_1_2_server_is_under() {
        let root = authority("Shop Root", None);
        let leaf = valid(Some(&root));
        let (addr, server) = serving(sending(
            vec![leaf.der.clone()],
            leaf.private(),
            &[&rustls::version::TLS12],
        ));
        let config = Arc::new(floored(Some("1.3"), roots(&[&root])).with_no_client_auth());
        assert_eq!(
            failed(addr, server, "localhost", config, "1.3"),
            Diagnosis::VersionNotAccepted { floor: "1.3" }
        );
    }

    /// A fatal alert record, as a server that is not `rustls` writes it.
    const HANDSHAKE_FAILURE: &[u8] = &[0x15, 0x03, 0x03, 0x00, 0x02, 0x02, 0x28];
    const PROTOCOL_VERSION: &[u8] = &[0x15, 0x03, 0x03, 0x00, 0x02, 0x02, 0x46];

    /// A server's `handshake_failure` alert is a cipher mismatch, and its `protocol_version`
    /// alert is a version mismatch under the floor the handshake ran with.
    #[test]
    fn tls_diagnosis_reads_a_recorded_alert() {
        let (addr, server) = answering(HANDSHAKE_FAILURE);
        assert_eq!(
            failed(addr, server, "localhost", trusting(&[]), "1.2"),
            Diagnosis::NoCommonCipher
        );
        let (addr, server) = answering(PROTOCOL_VERSION);
        assert_eq!(
            failed(addr, server, "localhost", trusting(&[]), "1.2"),
            Diagnosis::VersionNotAccepted { floor: "1.2" }
        );
        let asked = Context {
            asked: true,
            floor: "1.2",
        };
        assert_eq!(
            of_rustls(
                &rustls::Error::AlertReceived(AlertDescription::HandshakeFailure),
                asked
            ),
            Diagnosis::ClientCertificateRequired,
            "after the server asked for a certificate, its alert names the certificate"
        );
    }

    /// A server that requires a client certificate, under each version, is told apart from every
    /// other failure. Under TLS 1.3 the server's alert arrives on the first read.
    #[test]
    fn tls_diagnosis_names_a_required_client_certificate() {
        for version in [&rustls::version::TLS12, &rustls::version::TLS13] {
            let root = authority("Shop Root", None);
            let leaf = valid(Some(&root));
            let clients = authority("Shop Clients", None);
            let verifier = rustls::server::WebPkiClientVerifier::builder_with_provider(
                Arc::new(roots(&[&clients])),
                provider(),
            )
            .build()
            .expect("the client verifier");
            let config = rustls::ServerConfig::builder_with_provider(provider())
                .with_protocol_versions(&[version])
                .expect("the version")
                .with_client_cert_verifier(verifier)
                .with_single_cert(vec![leaf.der.clone()], leaf.private())
                .expect("the certificate and the key pair");
            let (addr, server) = serving(config);
            assert_eq!(
                failed(addr, server, "localhost", trusting(&[&root]), "1.2"),
                Diagnosis::ClientCertificateRequired,
                "under {version:?}"
            );
        }
    }

    /// A handshake that succeeds reads back no diagnosis, and its session reads as before.
    #[test]
    fn tls_diagnosis_leaves_a_good_handshake_alone() {
        let root = authority("Shop Root", None);
        let leaf = valid(Some(&root));
        let (addr, server) = serving(sending(
            vec![leaf.der.clone()],
            leaf.private(),
            rustls::ALL_VERSIONS,
        ));
        let heard = exchange(addr, "localhost", trusting(&[&root]), "1.2").expect("the exchange");
        server.join().expect("the server thread panicked");
        assert_eq!(heard, "pong\n");
    }

    /// One verdict case: its name, the inner verifier, the leaf, the intermediates and the name.
    type Case<'a> = (
        &'a str,
        Arc<dyn ServerCertVerifier>,
        &'a Issued,
        Vec<CertificateDer<'a>>,
        &'a ServerName<'a>,
    );

    /// The wrapper accepts and rejects exactly what the inner verifier does, for a good chain,
    /// each chain failure above, and a pinned self-signed peer.
    #[test]
    fn tls_diagnosis_wrapper_changes_no_verdict() {
        let root = authority("Shop Root", None);
        let intermediate = authority("Shop Issuing", Some(&root));
        let good = valid(Some(&intermediate));
        let lone = valid(None);
        let expired = server(Some(&intermediate), (2000, 1, 1), (2001, 1, 1));
        let early = server(Some(&intermediate), (2998, 1, 1), (2999, 1, 1));
        let other_root = authority("Other Root", None);

        let webpki = |anchors: &[&Issued]| -> Arc<dyn ServerCertVerifier> {
            WebPkiServerVerifier::builder_with_provider(Arc::new(roots(anchors)), provider())
                .build()
                .expect("the verifier")
        };
        let pinned = |pin: &str| -> Arc<dyn ServerCertVerifier> {
            Arc::new(PresentedKey {
                pinned: Some(vec![super::super::pinned_key(pin).expect("a pin")]),
                provider: provider(),
            })
        };
        let localhost = ServerName::try_from("localhost").expect("a name");
        let elsewhere = ServerName::try_from("other.example").expect("a name");
        let now = UnixTime::now();
        let cases: Vec<Case<'_>> = vec![
            (
                "a good chain",
                webpki(&[&root]),
                &good,
                vec![intermediate.der.clone()],
                &localhost,
            ),
            (
                "a private CA",
                webpki(&[&other_root]),
                &good,
                vec![intermediate.der.clone()],
                &localhost,
            ),
            (
                "a self-signed leaf",
                webpki(&[&root]),
                &lone,
                Vec::new(),
                &localhost,
            ),
            (
                "a missing intermediate",
                webpki(&[&root]),
                &good,
                Vec::new(),
                &localhost,
            ),
            (
                "another name",
                webpki(&[&root]),
                &good,
                vec![intermediate.der.clone()],
                &elsewhere,
            ),
            (
                "expired",
                webpki(&[&root]),
                &expired,
                vec![intermediate.der.clone()],
                &localhost,
            ),
            (
                "not yet valid",
                webpki(&[&root]),
                &early,
                vec![intermediate.der.clone()],
                &localhost,
            ),
            (
                "a pinned peer",
                pinned(&lone.pin()),
                &lone,
                Vec::new(),
                &localhost,
            ),
            (
                "another pin",
                pinned(&good.pin()),
                &lone,
                Vec::new(),
                &localhost,
            ),
        ];
        for (case, inner, leaf, intermediates, name) in cases {
            let wrapped = diagnosing(Arc::clone(&inner));
            let plain = inner.verify_server_cert(&leaf.der, &intermediates, name, &[], now);
            let judged = wrapped.verify_server_cert(&leaf.der, &intermediates, name, &[], now);
            assert_eq!(plain.is_ok(), judged.is_ok(), "{case}");
            if let (Err(plain), Err(judged)) = (plain, judged) {
                let seen = |error: rustls::Error| {
                    let why = io::Error::new(io::ErrorKind::InvalidData, error);
                    diagnosed(why, Context::default()).to_string()
                };
                let plain = seen(plain);
                assert_eq!(plain, seen(judged), "{case}: a caller reads the same text");
                assert!(
                    !plain.contains("Diagnosed"),
                    "{case}: the text is the one rustls gave: {plain}"
                );
            }
        }
    }

    /// The locked `rustls` is the version the matches were reviewed against. A `rustls` update
    /// turns this red, and the session that updates it reads the new error variants into the
    /// matches above and moves [`REVIEWED_RUSTLS`].
    #[test]
    fn tls_diagnosis_was_reviewed_against_the_locked_rustls() {
        let lock = include_str!("../../../../Cargo.lock");
        let mut lines = lock.lines();
        let mut locked = None;
        while let Some(line) = lines.next() {
            if line == "name = \"rustls\"" {
                locked = lines
                    .next()
                    .and_then(|version| version.strip_prefix("version = \""))
                    .and_then(|version| version.strip_suffix('"'));
                break;
            }
        }
        assert_eq!(
            locked,
            Some(REVIEWED_RUSTLS),
            "rustls moved: read its new error variants into nvs_host::tls::diagnosis, then move \
             REVIEWED_RUSTLS"
        );
    }
}
