//! The client's sign-in (RFC 4252), over the transport's messages: the `ssh-userauth` service,
//! then `publickey`, `password` and `keyboard-interactive` (RFC 4256).
//!
//! **The order.** The first request is the first method the credentials hold, in the order
//! `publickey`, `password`, `keyboard-interactive`. It is sent at once, without a `none` request
//! to learn the server's methods first, which saves a round trip on every connection. A refusal
//! names the methods the server accepts, and the next request is the next method in the same
//! order that the server names and the credentials hold. Each method is tried once, so a wrong
//! password is never sent twice. `keyboard-interactive` answers every prompt with the password,
//! because many servers offer only that method for a password.
//!
//! **An RSA key signs with SHA-2 only.** The client offers `ext-info-c` in its first `KEXINIT`,
//! and the server answers with `EXT_INFO` and its `server-sig-algs` (RFC 8308). The first of
//! `rsa-sha2-512` and `rsa-sha2-256` that it names is used. A server that names neither cannot
//! check an RSA signature this client makes, so `publickey` is skipped for it. A server that sends
//! no `server-sig-algs` is sent `rsa-sha2-512`. `ssh-rsa`, with SHA-1, is never used.
//!
//! **A `publickey` request is signed at once.** There is one key, so asking whether the server
//! would take it first (`SSH_MSG_USERAUTH_PK_OK`) costs a round trip and decides nothing.
//!
//! **A banner is read and discarded.** A request for a new password ends the sign-in, since a
//! program cannot choose one.

use ring::rand::SystemRandom;

use crate::key::PrivateKey;
use crate::transport::Transport;
use crate::wire::{Reader, Writer};
use crate::{Error, MAX_PACKET};

pub(crate) const MSG_SERVICE_REQUEST: u8 = 5;
pub(crate) const MSG_SERVICE_ACCEPT: u8 = 6;
pub(crate) const MSG_EXT_INFO: u8 = 7;
pub(crate) const MSG_USERAUTH_REQUEST: u8 = 50;
pub(crate) const MSG_USERAUTH_FAILURE: u8 = 51;
pub(crate) const MSG_USERAUTH_SUCCESS: u8 = 52;
pub(crate) const MSG_USERAUTH_BANNER: u8 = 53;
/// `PK_OK` under `publickey`, `PASSWD_CHANGEREQ` under `password`, `INFO_REQUEST` under
/// `keyboard-interactive`: one number, read by the method in progress.
pub(crate) const MSG_USERAUTH_60: u8 = 60;
pub(crate) const MSG_USERAUTH_INFO_RESPONSE: u8 = 61;

pub(crate) const USERAUTH: &[u8] = b"ssh-userauth";
pub(crate) const CONNECTION: &[u8] = b"ssh-connection";

/// The most `keyboard-interactive` rounds answered in one sign-in. A password prompt takes one,
/// and some servers end with a round of no prompts.
const MAX_INFO_ROUNDS: u8 = 3;

/// The most prompts one `keyboard-interactive` round may hold.
const MAX_PROMPTS: u32 = 16;

/// Who signs in, and with what.
#[derive(Debug)]
pub struct Credentials {
    /// The user name.
    pub user: String,
    /// The password, for `password` and `keyboard-interactive`.
    pub password: Option<String>,
    /// The private key, for `publickey`.
    pub key: Option<PrivateKey>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Method {
    PublicKey,
    Password,
    KeyboardInteractive,
}

impl Method {
    const ORDER: [Self; 3] = [Self::PublicKey, Self::Password, Self::KeyboardInteractive];

    fn name(self) -> &'static str {
        match self {
            Self::PublicKey => "publickey",
            Self::Password => "password",
            Self::KeyboardInteractive => "keyboard-interactive",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Idle,
    Service,
    Trying(Method),
    Done,
}

/// One sign-in in progress.
pub(crate) struct SignIn {
    credentials: Credentials,
    state: State,
    tried: Vec<Method>,
    /// The server's `server-sig-algs`, once its `EXT_INFO` names them. It is the list as the
    /// server sent it, with commas, because a `String` per name may take 24 times the packet.
    sig_algs: Option<String>,
    info_rounds: u8,
    /// The method and algorithm that signed in, such as `publickey rsa-sha2-512`.
    signed_in_by: Option<String>,
    rng: SystemRandom,
}

impl SignIn {
    pub(crate) fn new(credentials: Credentials) -> Self {
        Self {
            credentials,
            state: State::Idle,
            tried: Vec::new(),
            sig_algs: None,
            info_rounds: 0,
            signed_in_by: None,
            rng: SystemRandom::new(),
        }
    }

    pub(crate) fn signed_in_by(&self) -> Option<&str> {
        self.signed_in_by.as_deref()
    }

    /// Asks for the `ssh-userauth` service, once the first key exchange is done.
    pub(crate) fn start(&mut self, transport: &mut Transport) -> Result<(), Error> {
        if self.state != State::Idle {
            return Ok(());
        }
        let mut w = Writer::new();
        w.byte(MSG_SERVICE_REQUEST).string(USERAUTH);
        transport.send(w.0)?;
        self.state = State::Service;
        Ok(())
    }

    /// Reads one message of the sign-in. Returns whether the server accepted it.
    pub(crate) fn on_message(
        &mut self,
        transport: &mut Transport,
        payload: &[u8],
    ) -> Result<bool, Error> {
        let mut r = Reader::new(&payload[1..]);
        match (payload[0], self.state) {
            (MSG_EXT_INFO, _) => {
                self.read_ext_info(&mut r)?;
                Ok(false)
            }
            (MSG_USERAUTH_BANNER, _) => Ok(false),
            (MSG_SERVICE_ACCEPT, State::Service) => {
                if r.string()? != USERAUTH {
                    return Err(Error::Protocol(
                        "the server accepted a service the client did not ask for".into(),
                    ));
                }
                let methods: Vec<&str> = Method::ORDER.iter().map(|m| m.name()).collect();
                self.try_next(transport, &methods)?;
                Ok(false)
            }
            (MSG_USERAUTH_FAILURE, State::Trying(method)) => {
                let methods = r.name_list()?;
                let partial = r.boolean()?;
                if partial {
                    // The method was right and the server wants another one as well.
                    self.tried.push(method);
                }
                self.try_next(transport, &methods)?;
                Ok(false)
            }
            (MSG_USERAUTH_SUCCESS, State::Trying(method)) => {
                self.state = State::Done;
                // The list may fill a packet, and the connection may stay in a pool.
                self.sig_algs = None;
                if self.signed_in_by.is_none() {
                    self.signed_in_by = Some(method.name().to_owned());
                }
                Ok(true)
            }
            (MSG_USERAUTH_60, State::Trying(Method::Password)) => Err(Error::Auth(format!(
                "the server requires a new password for {}",
                self.credentials.user
            ))),
            (MSG_USERAUTH_60, State::Trying(Method::KeyboardInteractive)) => {
                self.answer_prompts(transport, &mut r)?;
                Ok(false)
            }
            (number, _) => Err(Error::Protocol(format!(
                "message {number} arrived during the sign-in"
            ))),
        }
    }

    fn read_ext_info(&mut self, r: &mut Reader<'_>) -> Result<(), Error> {
        let count = r.uint32()?;
        for _ in 0..count {
            let name = r.string()?;
            let value = r.string()?;
            if name == b"server-sig-algs" {
                self.sig_algs = Some(String::from_utf8_lossy(value).into_owned());
            }
        }
        Ok(())
    }

    /// The algorithm the key signs with on this server, or `None` when the server checks none
    /// of the key's algorithms.
    fn key_algorithm(&self, key: &PrivateKey) -> Option<&'static str> {
        let wanted = key.algorithms();
        match &self.sig_algs {
            Some(list) => wanted
                .iter()
                .copied()
                .find(|a| list.split(',').any(|s| s == *a)),
            None => wanted.first().copied(),
        }
    }

    fn holds(&self, method: Method) -> bool {
        match method {
            Method::PublicKey => self
                .credentials
                .key
                .as_ref()
                .is_some_and(|key| self.key_algorithm(key).is_some()),
            Method::Password | Method::KeyboardInteractive => self.credentials.password.is_some(),
        }
    }

    /// Sends the next method the server accepts and the credentials hold, or ends the sign-in.
    fn try_next(&mut self, transport: &mut Transport, accepted: &[&str]) -> Result<(), Error> {
        if let State::Trying(method) = self.state
            && !self.tried.contains(&method)
        {
            self.tried.push(method);
        }
        let next = Method::ORDER
            .into_iter()
            .find(|m| !self.tried.contains(m) && accepted.contains(&m.name()) && self.holds(*m));
        let Some(method) = next else {
            return Err(Error::Auth(format!(
                "the server did not accept the sign-in as {}; it accepts {}",
                self.credentials.user,
                if accepted.is_empty() {
                    "no method".to_owned()
                } else {
                    crate::wire::shown(accepted.join(", ").as_bytes())
                }
            )));
        };
        self.state = State::Trying(method);
        let user = self.credentials.user.as_bytes();
        let mut w = Writer::new();
        w.byte(MSG_USERAUTH_REQUEST)
            .string(user)
            .string(CONNECTION)
            .string(method.name().as_bytes());
        match method {
            Method::PublicKey => {
                let key = self.credentials.key.as_ref().ok_or(Error::Crypto)?;
                let algorithm = self.key_algorithm(key).ok_or(Error::Crypto)?;
                let session_id = transport.session_id().ok_or(Error::Crypto)?;
                let mut signed = Writer::new();
                signed.string(session_id);
                signed.raw(&w.0);
                signed
                    .boolean(true)
                    .string(algorithm.as_bytes())
                    .string(key.blob());
                let signature = key.sign(algorithm, &signed.0, &self.rng)?;
                w.boolean(true)
                    .string(algorithm.as_bytes())
                    .string(key.blob())
                    .string(&signature);
                self.signed_in_by = Some(format!("publickey {algorithm}"));
            }
            Method::Password => {
                let password = self.credentials.password.as_deref().unwrap_or_default();
                w.boolean(false).string(password.as_bytes());
                self.signed_in_by = None;
            }
            Method::KeyboardInteractive => {
                w.string(b"").string(b"");
                self.signed_in_by = None;
            }
        }
        transport.send(w.0)
    }

    /// Answers a `keyboard-interactive` round: the password for every prompt.
    fn answer_prompts(
        &mut self,
        transport: &mut Transport,
        r: &mut Reader<'_>,
    ) -> Result<(), Error> {
        self.info_rounds += 1;
        if self.info_rounds > MAX_INFO_ROUNDS {
            return Err(Error::Auth(format!(
                "the server asked more than {MAX_INFO_ROUNDS} rounds of questions"
            )));
        }
        let _name = r.string()?;
        let _instruction = r.string()?;
        let _language = r.string()?;
        let prompts = r.uint32()?;
        if prompts > MAX_PROMPTS {
            return Err(Error::Auth(format!(
                "the server asked {prompts} questions at once"
            )));
        }
        for _ in 0..prompts {
            let _prompt = r.string()?;
            let _echo = r.boolean()?;
        }
        let password = self.credentials.password.as_deref().unwrap_or_default();
        let mut w = Writer::new();
        w.byte(MSG_USERAUTH_INFO_RESPONSE).uint32(prompts);
        for _ in 0..prompts {
            w.string(password.as_bytes());
        }
        if w.0.len() > MAX_PACKET / 2 {
            return Err(Error::Auth("the answers do not fit one packet".into()));
        }
        transport.send(w.0)
    }
}
