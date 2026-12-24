//! The servers of comics. Each kind has a module of its own, and nothing else
//! speaks to a server, nor reads its vocabulary.

mod file;
pub mod kavita;
pub mod komga;
pub mod opds;

use std::fmt;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use ureq::http::Response;
use ureq::http::header::CONTENT_TYPE;
use ureq::tls::{RootCerts, TlsConfig};
use ureq::{Agent, Body, RequestBuilder, ResponseExt};
use url::form_urlencoded::byte_serialize;

use crate::notes::Notes;
use crate::shelf::{Shelf, ShelfId};

/// How the application names itself to a server.
const NAME: &str = "Hearth Reader";
/// A server on the other side of the room answers well before.
const CONNECT_WITHIN: Duration = Duration::from_secs(5);
/// A page of a book that a slow machine has to unpack.
const ANSWER_WITHIN: Duration = Duration::from_secs(60);
/// How many times the address that the reader typed may lead to another one.
const MOST_REDIRECTS: u32 = 5;
/// Larger than any page of a book, in bytes.
const LARGEST_ANSWER: u64 = 128 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// It is off, or on another network.
    #[error("the server cannot be reached: {0}")]
    Unreachable(#[source] ureq::Error),
    /// Its certificate is not one that the system accepts.
    #[error("the server cannot be trusted: {0}")]
    Untrusted(#[source] ureq::Error),
    /// The password is wrong, or the reader was signed out.
    #[error("the server does not let this reader in")]
    Refused,
    /// It does not have what the application asks for.
    #[error("the server is too old")]
    TooOld,
    #[error("no known server answers at this address")]
    Unknown,
    #[error("the server failed: {0}")]
    Failed(#[source] ureq::Error),
}

impl From<ureq::Error> for Error {
    fn from(error: ureq::Error) -> Self {
        match error {
            ureq::Error::StatusCode(401 | 403) => Self::Refused,
            ureq::Error::Io(ref refused) if refuses_certificate(refused) => Self::Untrusted(error),
            ureq::Error::Io(_)
            | ureq::Error::Timeout(_)
            | ureq::Error::HostNotFound
            | ureq::Error::ConnectionFailed => Self::Unreachable(error),
            _ => Self::Failed(error),
        }
    }
}

fn refuses_certificate(error: &io::Error) -> bool {
    error
        .get_ref()
        .and_then(|error| error.downcast_ref())
        .is_some_and(|error| matches!(error, rustls::Error::InvalidCertificate(_)))
}

/// Never shown, not even in a journal.
#[derive(Clone, PartialEq, Eq)]
pub struct Password(pub String);

impl fmt::Debug for Password {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Password")
    }
}

impl Error {
    /// Whether this says nothing of what was asked, but only of the server, or of
    /// what stands before it.
    pub fn is_passing(&self) -> bool {
        match self {
            Self::Unreachable(_) | Self::Untrusted(_) => true,
            Self::Refused | Self::Unknown | Self::TooOld => false,
            Self::Failed(error) => {
                matches!(error, ureq::Error::StatusCode(429 | 502..=504))
            }
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Komga,
    Kavita,
    /// Any server that has a catalogue.
    Opds,
}

impl Kind {
    /// The most able first: some have a catalogue too.
    const ALL: [Self; 3] = [Self::Komga, Self::Kavita, Self::Opds];

    /// As its readers know it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Komga => "Komga",
            Self::Kavita => "Kavita",
            Self::Opds => "OPDS",
        }
    }

    /// Whether its readers sign in with their email address.
    pub fn is_by_mail(self) -> bool {
        self == Self::Komga
    }

    /// Whether it can be told where the reader is.
    pub fn is_told_places(self) -> bool {
        self != Self::Opds
    }

    /// Whether it tells the last series that changed, or only lists them.
    pub fn tells_what_is_new(self) -> bool {
        self != Self::Opds
    }

    /// The port that it listens to unless its owner changed it, if it has one.
    fn port(self) -> Option<u16> {
        match self {
            Self::Komga => Some(25600),
            Self::Kavita => Some(5000),
            Self::Opds => None,
        }
    }

    /// The server of this kind that answers there, if any does.
    fn answers(self, site: &Site) -> Result<Option<Found>> {
        let address = match self {
            Self::Komga => komga::answers(site)?,
            Self::Kavita => kavita::answers(site)?,
            Self::Opds => return opds::answers(&site.address),
        };
        Ok(address.map(|address| Found {
            kind: self,
            address,
            is_open: false,
        }))
    }
}

/// A server that was found, before anyone signs in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    pub kind: Kind,
    /// Without a slash at its end, but for that of a catalogue.
    pub address: String,
    /// Whether anyone can read there, without a name nor a password.
    pub is_open: bool,
}

/// A reader who is signed in, to be kept from one run to the next.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub kind: Kind,
    pub address: String,
    pub name: String,
    /// Stands for the password, which is not kept where the server has something
    /// else to give.
    key: String,
}

impl Account {
    /// What belongs to this reader is kept under it, and not for another: two
    /// words, whatever the name holds.
    pub fn reader(&self) -> String {
        let name: String = byte_serialize(self.name.as_bytes()).collect();
        format!("{} {name}", self.address)
    }

    /// Where the server is, for the reader to see. The rest of the address of a
    /// catalogue may hold a key, when there is no name to open it.
    pub fn site(&self) -> &str {
        let rest = self.address.split_once("://").map_or("", |(_, rest)| rest);
        match rest.split_once('/') {
            Some((_, path)) if self.name.is_empty() => {
                &self.address[..self.address.len() - path.len() - 1]
            }
            _ => &self.address,
        }
    }
}

impl fmt::Debug for Account {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Never the key, which may be in the address too: this may end up in a
        // journal.
        write!(formatter, "{:?}", self.kind)
    }
}

/// Looks for a server at the address that the reader typed, which may lack what
/// people leave out: "http://", and the port. What it finds is where the server
/// itself is, and no address that only leads there; but for a catalogue behind a
/// password, which is found by [`sign_in`].
pub fn find(typed: &str) -> Result<Found> {
    let typed = without_name(typed.trim().trim_end_matches('/'));
    let mut failure = None;
    let mut is_something_there = false;
    for (kinds, address) in candidates(&typed) {
        let site = Site::unknown(&address);
        for kind in kinds {
            match kind.answers(&site) {
                Ok(Some(found)) => return Ok(found),
                Ok(None) => is_something_there = true,
                // The addresses that are left are less safe.
                Err(error @ Error::Untrusted(_)) => return Err(error),
                Err(error) => {
                    failure.get_or_insert(error);
                    // Nor would another kind be reached there.
                    break;
                }
            }
        }
    }
    Err(failure
        .filter(|_| !is_something_there)
        .unwrap_or(Error::Unknown))
}

/// Leaves out the name and the password that an address may hold: they are asked
/// for, and an address is shown.
fn without_name(typed: &str) -> String {
    let (scheme, rest) = match typed.find("://") {
        Some(at) => typed.split_at(at + 3),
        None => ("", typed),
    };
    let host = rest.split('/').next().unwrap_or(rest);
    let name = host.rfind('@').map_or(0, |at| at + 1);
    format!("{scheme}{}", &rest[name..])
}

/// The addresses to try, and the kinds to look for at each.
fn candidates(typed: &str) -> Vec<(Vec<Kind>, String)> {
    let all = || Kind::ALL.to_vec();
    if typed.contains("://") {
        return vec![(all(), typed.to_owned())];
    }
    let host = typed.split('/').next().unwrap_or(typed);
    // An IPv6 address is between brackets.
    let has_port = host
        .rsplit_once(':')
        .is_some_and(|(_, port)| !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()));
    if has_port {
        return vec![
            (all(), format!("http://{typed}")),
            (all(), format!("https://{typed}")),
        ];
    }
    let path = &typed[host.len()..];
    Kind::ALL
        .into_iter()
        .filter_map(|kind| Some((vec![kind], format!("http://{host}:{}{path}", kind.port()?))))
        .chain([
            (all(), format!("https://{typed}")),
            (all(), format!("http://{typed}")),
        ])
        .collect()
}

/// Signs a reader in.
pub fn sign_in(found: &Found, name: &str, password: &str) -> Result<Account> {
    let site = Site::new(&found.address, None);
    let address = found.address.clone();
    let (address, key) = match found.kind {
        Kind::Komga => (address, komga::sign_in(&site, name, password)?),
        Kind::Kavita => (address, kavita::sign_in(&site, name, password)?),
        Kind::Opds => opds::sign_in(found, name, password)?,
    };
    Ok(Account {
        kind: found.kind,
        address,
        name: name.to_owned(),
        key,
    })
}

/// What the reader of this account can read. Where they are in each book is kept
/// in the file `places` when the server cannot be told.
pub fn open(account: &Account, shelf: ShelfId, places: &Path) -> io::Result<Arc<dyn Shelf>> {
    let site = Site::new(&account.address, Some(&account.key));
    Ok(match account.kind {
        Kind::Komga => Arc::new(komga::Komga::new(site, shelf)),
        Kind::Kavita => Arc::new(kavita::Kavita::new(site, &account.key, shelf)),
        Kind::Opds => {
            let places = Notes::open(places.to_owned())?;
            Arc::new(opds::Opds::new(account, shelf, places).map_err(io::Error::other)?)
        }
    })
}

fn agent(redirects: u32) -> Agent {
    Agent::config_builder()
        .max_redirects(redirects)
        .timeout_connect(Some(CONNECT_WITHIN))
        .timeout_global(Some(ANSWER_WITHIN))
        .user_agent(NAME)
        .tls_config(
            TlsConfig::builder()
                // A server at home may have a certificate of its owner's own.
                .root_certs(RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .into()
}

/// Where a server is, and the key that opens it. Its calls block.
struct Site {
    agent: Agent,
    address: String,
    key: Option<String>,
}

impl Site {
    /// Where a server is known to be. What is told to it goes nowhere else.
    fn new(address: &str, key: Option<&str>) -> Self {
        Self {
            agent: agent(0),
            address: address.to_owned(),
            key: key.map(str::to_owned),
        }
    }

    /// Where there may be a server, or what leads to one.
    fn unknown(address: &str) -> Self {
        Self {
            agent: agent(MOST_REDIRECTS),
            address: address.to_owned(),
            key: None,
        }
    }

    fn url(&self, path: &str) -> String {
        format!("{}/{path}", self.address)
    }

    /// Both kinds of servers read the key in this header.
    fn signed<B>(&self, request: RequestBuilder<B>) -> RequestBuilder<B> {
        match &self.key {
            Some(key) => request.header("X-API-Key", key),
            None => request,
        }
    }

    fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
        read(self.ask(path, query)?)
    }

    /// The file of a picture.
    fn picture(&self, path: &str, query: &[(&str, &str)]) -> Result<Vec<u8>> {
        bytes(self.ask(path, query)?, LARGEST_ANSWER)
    }

    fn ask(&self, path: &str, query: &[(&str, &str)]) -> Result<Response<Body>> {
        let request = self.signed(self.agent.get(self.url(path)));
        // Servers convert to these what the application could not show.
        let accepted = "application/json, image/jpeg, image/png, image/webp, image/gif";
        let request = request
            .header("Accept", accepted)
            .query_pairs(query.iter().copied());
        answered(request.call())
    }

    fn post<T: DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
        body: &impl Serialize,
    ) -> Result<T> {
        read(self.send(path, query, body)?)
    }

    fn send(
        &self,
        path: &str,
        query: &[(&str, &str)],
        body: &impl Serialize,
    ) -> Result<Response<Body>> {
        let request = self.signed(self.agent.post(self.url(path)));
        answered(request.query_pairs(query.iter().copied()).send_json(body))
    }
}

/// An address that leads to another one does not do what it was asked, and a page
/// of the web is not the server: it may be where one signs in to a network.
fn answered(answer: std::result::Result<Response<Body>, ureq::Error>) -> Result<Response<Body>> {
    let answer = answer?;
    if answer.status().is_redirection() {
        return Err(Error::Failed(ureq::Error::TooManyRedirects));
    }
    let kind = answer.headers().get(CONTENT_TYPE);
    if kind.is_some_and(|kind| kind.as_bytes().starts_with(b"text/html")) {
        return Err(Error::Unknown);
    }
    Ok(answer)
}

fn bytes(mut answer: Response<Body>, most: u64) -> Result<Vec<u8>> {
    let body = answer.body_mut().with_config().limit(most);
    Ok(body.read_to_vec()?)
}

fn read<T: DeserializeOwned>(answer: Response<Body>) -> Result<T> {
    Ok(serde_json::from_slice(&bytes(answer, LARGEST_ANSWER)?).map_err(ureq::Error::Json)?)
}

/// What a site answers without a key at a path that only one kind has, and the
/// address of the site that answered; `None` if it does not have the path either.
fn probe(site: &Site, path: &str) -> Result<Option<(String, Vec<u8>)>> {
    let answer = match site.ask(path, &[]) {
        Ok(answer) => answer,
        Err(error @ (Error::Unreachable(_) | Error::Untrusted(_))) => return Err(error),
        Err(_) => return Ok(None),
    };
    let end = answer.get_uri().to_string();
    let address = end.strip_suffix(path).map(|it| it.trim_end_matches('/'));
    // The password must not leave a safe address for one that is not.
    let is_less_safe = |it: &str| site.address.starts_with("https:") && !it.starts_with("https:");
    match address.filter(|it| !is_less_safe(it)) {
        Some(address) => Ok(Some((address.to_owned(), bytes(answer, LARGEST_ANSWER)?))),
        None => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_does_not_stay_in_an_address() {
        let kept = without_name("https://me:secret@comics.home/a@b");
        assert_eq!(kept, "https://comics.home/a@b");
        assert_eq!(without_name("me@nas:8080"), "nas:8080");
        assert_eq!(without_name("nas/a@b"), "nas/a@b");
    }

    #[test]
    fn an_address_may_lack_what_people_leave_out() {
        let addresses = |typed| {
            let candidates = candidates(typed).into_iter();
            candidates.map(|(_, address)| address).collect::<Vec<_>>()
        };
        assert_eq!(
            addresses("https://comics.home/k"),
            ["https://comics.home/k"]
        );
        assert_eq!(
            addresses("nas:8080/komga"),
            ["http://nas:8080/komga", "https://nas:8080/komga"]
        );
        assert_eq!(
            addresses("[fe80::1]"),
            [
                "http://[fe80::1]:25600",
                "http://[fe80::1]:5000",
                "https://[fe80::1]",
                "http://[fe80::1]"
            ]
        );
    }
}
