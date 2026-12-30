//! A pretend Active Directory to sign in to over LDAPS: people, groups in
//! groups, and how a domain controller answers, as far as Sentinel asks.

use std::collections::HashSet;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use anyhow::Context as _;
use futures_util::{SinkExt as _, StreamExt as _};
use ldap3_proto::LdapCodec;
use ldap3_proto::control::LdapControl;
use ldap3_proto::proto::{
    LdapBindCred, LdapBindResponse, LdapFilter, LdapMsg, LdapOp, LdapPartialAttribute, LdapResult,
    LdapResultCode, LdapSearchRequest, LdapSearchResultEntry, LdapSearchScope,
};
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, DnType, IsCa, KeyPair, KeyUsagePurpose};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls;
use tokio_rustls::rustls::pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio_util::codec::Framed;
use uuid::Uuid;

const BASE: &str = "DC=example,DC=org";
const IN_CHAIN: &str = "1.2.840.113556.1.4.1941";
const PAGED: usize = 1000;

/// Someone, or a group, in the pretend directory.
#[derive(Debug, Clone)]
pub struct Object {
    /// Never changes.
    pub guid: Uuid,
    /// The last number of its SID.
    pub rid: u32,
    /// A group; otherwise a person.
    pub group: bool,
    /// Name for people.
    pub name: String,
    /// Windows name.
    pub account: String,
    /// `name@domain`; people have one.
    pub principal: Option<String>,
    /// Email.
    pub email: Option<String>,
    /// Their password.
    pub password: String,
    /// The number at the end of an answer to the right password, such as
    /// `773`, when it does not let them in.
    pub trouble: Option<&'static str>,
    /// `userAccountControl`; 514 is turned off.
    pub control: u32,
    /// The groups it is directly in, by Windows name.
    pub groups: Vec<String>,
    /// The number of the group it is in without `memberOf` telling.
    pub primary: u32,
}

impl Object {
    /// `CN=...,OU=Staff,DC=example,DC=org`.
    pub fn dn(&self) -> String {
        let unit = if self.group { "Groups" } else { "Staff" };
        format!("CN={},OU={unit},{BASE}", self.name.replace(',', "\\,"))
    }

    fn sid(&self) -> Vec<u8> {
        let mut b = vec![1, 5, 0, 0, 0, 0, 0, 5];
        for n in [21, 1001, 2002, 3003, self.rid] {
            b.extend(u32::to_le_bytes(n));
        }
        b
    }

    /// The text form of its SID.
    pub fn sid_text(&self) -> String {
        format!("S-1-5-21-1001-2002-3003-{}", self.rid)
    }
}

/// What is in it; change it while it runs.
#[derive(Debug, Default)]
pub struct World {
    /// Everybody and every group.
    pub objects: Vec<Object>,
    /// Wrong passwords until an account is locked; 0: never.
    pub lockout: u32,
    /// Minutes after which it forgets wrong passwords.
    pub forgets_after: i64,
    /// Refuses every search, as a sick server does.
    pub sick: bool,
    /// The names of everyone who tried a password, and whether it was right.
    pub tries: Vec<(String, bool)>,
    /// Searches answered.
    pub searches: usize,
    next: u32,
}

impl World {
    /// A small one: `svc-sentinel` (password `look-only`) reads it. The
    /// password of everyone else is `<name>-password`.
    pub fn example() -> Self {
        let mut w = Self {
            next: 1100,
            ..Self::default()
        };
        w.group("Domain Admins", &[]).rid = 512;
        w.group("Domain Users", &[]).rid = 513;
        w.group("Sentinel-Admins", &[]);
        w.group("Sentinel-Network", &[]);
        w.group("Network Team", &["Sentinel-Network"]);
        w.group("Sentinel-Viewers", &[]);
        w.person("svc-sentinel", "Sentinel", &[]).password = "look-only".to_owned();
        w.person("amorgan", "Alex Morgan", &["Sentinel-Admins", "Domain Admins"]);
        w.person("jrivera", "Jordan Rivera", &["Network Team"]);
        w.person("mchen", "Chen, Mei", &["Sentinel-Viewers"]);
        w.person("kosei", "Kofi Osei", &[]);
        w
    }

    /// Adds a group.
    pub fn group(&mut self, name: &str, groups: &[&str]) -> &mut Object {
        self.add(true, name, name, groups)
    }

    /// Adds a person.
    pub fn person(&mut self, account: &str, name: &str, groups: &[&str]) -> &mut Object {
        let p = self.add(false, account, name, groups);
        p.principal = Some(format!("{account}@example.org"));
        p.email = Some(format!("{account}@example.org"));
        p
    }

    fn add(&mut self, group: bool, account: &str, name: &str, groups: &[&str]) -> &mut Object {
        self.next += 1;
        self.objects.push(Object {
            // Bytes that are not text, as real ones are.
            guid: Uuid::from_u128(0xf0a7_c1e5_2b84_4d6f_9c3a_0000_0000_0000 | u128::from(self.next)),
            rid: self.next,
            group,
            name: name.to_owned(),
            account: account.to_owned(),
            principal: None,
            email: None,
            password: format!("{account}-password"),
            trouble: None,
            control: 512,
            groups: groups.iter().map(|g| (*g).to_owned()).collect(),
            primary: 513,
        });
        let last = self.objects.len() - 1;
        &mut self.objects[last]
    }

    /// The person or group with this Windows name.
    pub fn of(&mut self, account: &str) -> &mut Object {
        self.objects
            .iter_mut()
            .find(|o| o.account == account)
            .unwrap_or_else(|| panic!("nobody called {account}"))
    }

    /// Takes someone or a group away.
    pub fn remove(&mut self, account: &str) {
        self.objects.retain(|o| o.account != account);
    }

    fn by_name(&self, name: &str) -> Option<&Object> {
        let is = |a: &str| a.eq_ignore_ascii_case(name);
        self.objects.iter().find(|o| {
            is(&o.dn()) || o.principal.as_deref().is_some_and(is) || is(&format!("EXAMPLE\\{}", o.account))
        })
    }

    /// In the group with this name, directly or through others.
    fn is_in(&self, o: &Object, group_dn: &str) -> bool {
        let mut seen = HashSet::new();
        let mut open: Vec<&str> = o.groups.iter().map(String::as_str).collect();
        while let Some(g) = open.pop() {
            if !seen.insert(g) {
                continue;
            }
            if let Some(g) = self.objects.iter().find(|x| x.group && x.account == g) {
                if g.dn().eq_ignore_ascii_case(group_dn) {
                    return true;
                }
                open.extend(g.groups.iter().map(String::as_str));
            }
        }
        false
    }

    fn values(o: &Object, name: &str) -> Vec<Vec<u8>> {
        let one = |v: &str| vec![v.as_bytes().to_vec()];
        let some = |v: &Option<String>| v.as_deref().map(one).unwrap_or_default();
        match name.to_ascii_lowercase().as_str() {
            "objectclass" if o.group => vec![b"top".to_vec(), b"group".to_vec()],
            "objectclass" => vec![b"top".to_vec(), b"person".to_vec(), b"user".to_vec()],
            "objectcategory" => one(if o.group { "group" } else { "person" }),
            "objectguid" => vec![o.guid.to_bytes_le().to_vec()],
            "objectsid" => vec![o.sid()],
            "samaccountname" => one(&o.account),
            "userprincipalname" => some(&o.principal),
            "displayname" if !o.group => one(&o.name),
            "cn" => one(&o.name),
            "mail" => some(&o.email),
            "useraccountcontrol" if !o.group => one(&o.control.to_string()),
            "accountexpires" if !o.group => one("9223372036854775807"),
            "primarygroupid" if !o.group => one(&o.primary.to_string()),
            // Global, for security.
            "grouptype" if o.group => one("-2147483646"),
            _ => Vec::new(),
        }
    }

    fn matches(&self, o: &Object, f: &LdapFilter) -> bool {
        let any = |name: &str, test: &dyn Fn(&str) -> bool| {
            Self::values(o, name)
                .iter()
                .any(|v| std::str::from_utf8(v).is_ok_and(|v| test(&v.to_lowercase())))
        };
        match f {
            LdapFilter::And(all) => all.iter().all(|f| self.matches(o, f)),
            LdapFilter::Or(all) => all.iter().any(|f| self.matches(o, f)),
            LdapFilter::Not(f) => !self.matches(o, f),
            LdapFilter::Equality(k, v) => any(k, &|x| x == v.to_lowercase()),
            LdapFilter::Present(k) => !Self::values(o, k).is_empty(),
            LdapFilter::Substring(k, s) => any(k, &|x| {
                s.initial
                    .as_ref()
                    .is_none_or(|i| x.starts_with(&i.to_lowercase()))
                    && s.any.iter().all(|a| x.contains(&a.to_lowercase()))
                    && s.final_.as_ref().is_none_or(|e| x.ends_with(&e.to_lowercase()))
            }),
            LdapFilter::Extensible(m) => {
                m.type_
                    .as_deref()
                    .is_some_and(|t| t.eq_ignore_ascii_case("memberOf"))
                    && m.matching_rule.as_deref() == Some(IN_CHAIN)
                    && self.is_in(o, &m.match_value)
            }
            _ => false,
        }
    }

    fn found(&self, r: &LdapSearchRequest) -> Result<Vec<&Object>, LdapResultCode> {
        let id = |prefix: &str| {
            r.base
                .strip_prefix(prefix)
                .and_then(|b| b.strip_suffix('>'))
                .map(str::to_owned)
        };
        if r.scope == LdapSearchScope::Subtree {
            return Ok(self
                .objects
                .iter()
                .filter(|o| self.matches(o, &r.filter))
                .collect());
        }
        let guid = id("<GUID=").and_then(|g| Uuid::parse_str(&g).ok());
        let sid = id("<SID=");
        let it = self
            .objects
            .iter()
            .find(|o| guid == Some(o.guid) || sid.as_deref() == Some(&o.sid_text()) || o.dn() == r.base)
            .ok_or(LdapResultCode::NoSuchObject)?;
        Ok(Some(it)
            .filter(|o| self.matches(o, &r.filter))
            .into_iter()
            .collect())
    }

    fn sign_in(&mut self, name: &str, password: &str) -> Result<(), String> {
        let refuse = |data: &str| {
            Err(format!(
                "80090308: LdapErr: DSID-0C090439, comment: AcceptSecurityContext error, data {data}, v4563"
            ))
        };
        let Some(o) = self.by_name(name) else {
            return refuse("52e");
        };
        let (account, right, trouble, off) = (
            o.account.clone(),
            o.password == password,
            o.trouble,
            o.control & 2 != 0,
        );
        self.tries.push((account, right));
        match trouble {
            _ if !right => refuse("52e"),
            _ if off => refuse("533"),
            Some(data) => refuse(data),
            None => Ok(()),
        }
    }
}

/// A running one. Stops when dropped.
#[derive(Debug)]
pub struct ServingDirectory {
    /// `localhost:port`.
    pub server: String,
    /// The certificate of the authority that issued its own.
    pub ca: String,
    /// What is in it.
    world: Arc<Mutex<World>>,
    task: JoinHandle<()>,
}

impl ServingDirectory {
    /// What is in it, to look at or change.
    pub fn world(&self) -> MutexGuard<'_, World> {
        self.world.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for ServingDirectory {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Starts one on a free port of this computer.
pub async fn serve_directory(world: World) -> anyhow::Result<ServingDirectory> {
    serve_directory_at(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)), world).await
}

/// Starts one at an address, with a new certificate for `localhost`.
pub async fn serve_directory_at(at: SocketAddr, world: World) -> anyhow::Result<ServingDirectory> {
    let mut ca = CertificateParams::new(Vec::new())?;
    ca.distinguished_name.push(DnType::CommonName, "Example Org CA");
    ca.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    let ca = CertifiedIssuer::self_signed(ca, KeyPair::generate()?)?;
    let key = KeyPair::generate()?;
    let cert = CertificateParams::new(vec!["localhost".to_owned()])?.signed_by(&key, &ca)?;
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_single_cert(
            vec![cert.der().clone()],
            PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key.serialize_der())),
        )?;
    let acceptor = TlsAcceptor::from(Arc::new(tls));
    let listener = TcpListener::bind(at).await.context("a port for the directory")?;
    let port = listener.local_addr()?.port();
    let world = Arc::new(Mutex::new(world));
    let shared = world.clone();
    let task = tokio::spawn(async move {
        let mut open = tokio::task::JoinSet::new();
        while let Ok((socket, _)) = listener.accept().await {
            let (acceptor, world) = (acceptor.clone(), shared.clone());
            open.spawn(async move {
                if let Err(e) = talk(socket, acceptor, world).await {
                    tracing::debug!(error = %e, "a connection to the pretend directory ended");
                }
            });
        }
    });
    Ok(ServingDirectory {
        server: format!("localhost:{port}"),
        ca: ca.pem(),
        world,
        task,
    })
}

fn done(code: LdapResultCode, message: &str) -> LdapResult {
    LdapResult {
        code,
        matcheddn: String::new(),
        message: message.to_owned(),
        referral: Vec::new(),
    }
}

async fn talk(socket: TcpStream, acceptor: TlsAcceptor, world: Arc<Mutex<World>>) -> anyhow::Result<()> {
    let mut stream = Framed::new(acceptor.accept(socket).await?, LdapCodec::default());
    let mut signed_in = false;
    while let Some(msg) = stream.next().await {
        let msg = msg?;
        let answers = {
            let mut world = world.lock().unwrap_or_else(PoisonError::into_inner);
            match msg.op {
                LdapOp::BindRequest(b) => {
                    let result = match &b.cred {
                        // The trap: a name without a password is a visitor,
                        // and visitors are welcome.
                        LdapBindCred::Simple(p) if p.is_empty() => done(LdapResultCode::Success, ""),
                        LdapBindCred::Simple(p) => match world.sign_in(&b.dn, p) {
                            Ok(()) => {
                                signed_in = true;
                                done(LdapResultCode::Success, "")
                            }
                            Err(why) => done(LdapResultCode::InvalidCredentials, &why),
                        },
                        _ => done(LdapResultCode::AuthMethodNotSupported, ""),
                    };
                    vec![(
                        LdapOp::BindResponse(LdapBindResponse {
                            res: result,
                            saslcreds: None,
                        }),
                        Vec::new(),
                    )]
                }
                LdapOp::SearchRequest(r) => search(&mut world, &r, &msg.ctrl, signed_in),
                LdapOp::UnbindRequest => return Ok(()),
                _ => continue,
            }
        };
        for (op, ctrl) in answers {
            stream
                .send(LdapMsg {
                    msgid: msg.msgid,
                    op,
                    ctrl,
                })
                .await?;
        }
    }
    Ok(())
}

type Answers = Vec<(LdapOp, Vec<LdapControl>)>;

fn search(world: &mut World, r: &LdapSearchRequest, ctrl: &[LdapControl], signed_in: bool) -> Answers {
    let end = |code| vec![(LdapOp::SearchResultDone(done(code, "")), Vec::new())];
    let entry = |dn: String, all: Vec<(&str, Vec<Vec<u8>>)>| {
        let attributes = all
            .into_iter()
            .filter(|(_, vals)| !vals.is_empty())
            .map(|(k, vals)| LdapPartialAttribute {
                atype: k.to_owned(),
                vals,
            })
            .collect();
        (
            LdapOp::SearchResultEntry(LdapSearchResultEntry { dn, attributes }),
            Vec::new(),
        )
    };
    if r.base.is_empty() && r.scope == LdapSearchScope::Base {
        let mut all = vec![entry(
            String::new(),
            vec![("defaultNamingContext", vec![BASE.as_bytes().to_vec()])],
        )];
        all.extend(end(LdapResultCode::Success));
        return all;
    }
    if !signed_in {
        return end(LdapResultCode::OperationsError);
    }
    world.searches += 1;
    if world.sick {
        return end(LdapResultCode::Busy);
    }
    if r.base == BASE && r.scope == LdapSearchScope::Base {
        let after = world.lockout.to_string().into_bytes();
        // Times are negative there, in steps of 100 ns.
        let window = (world.forgets_after * -600_000_000).to_string().into_bytes();
        let mut all = vec![entry(
            BASE.to_owned(),
            vec![
                ("lockoutThreshold", vec![after]),
                ("lockOutObservationWindow", vec![window]),
            ],
        )];
        all.extend(end(LdapResultCode::Success));
        return all;
    }
    let found = match world.found(r) {
        Ok(found) => found,
        Err(code) => return end(code),
    };
    let page = ctrl.iter().find_map(|c| match c {
        LdapControl::SimplePagedResults { size, cookie } => Some((
            usize::try_from(*size).unwrap_or(PAGED).min(PAGED),
            String::from_utf8_lossy(cookie).parse::<usize>().unwrap_or(0),
        )),
        _ => None,
    });
    let limit = usize::try_from(r.sizelimit).ok().filter(|n| *n > 0);
    let (size, from) = page.unwrap_or((limit.unwrap_or(PAGED), 0));
    let left = found.len().saturating_sub(from + size);
    let mut all: Answers = found
        .iter()
        .skip(from)
        .take(size)
        .map(|o| {
            entry(
                o.dn(),
                r.attrs
                    .iter()
                    .map(|a| (a.as_str(), World::values(o, a)))
                    .collect(),
            )
        })
        .collect();
    let cookie = if left > 0 {
        (from + size).to_string().into_bytes()
    } else {
        Vec::new()
    };
    let code = if left > 0 && page.is_none() {
        LdapResultCode::SizeLimitExceeded
    } else {
        LdapResultCode::Success
    };
    let paged = page.map(|_| LdapControl::SimplePagedResults { size: 0, cookie });
    all.push((
        LdapOp::SearchResultDone(done(code, "")),
        paged.into_iter().collect(),
    ));
    all
}
