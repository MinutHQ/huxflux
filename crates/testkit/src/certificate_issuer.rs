#![expect(clippy::indexing_slicing, reason = "a missing field gives null, and the test then fails")]

use std::{
    collections::HashSet,
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use aws_lc_rs::{
    digest::{SHA256, digest},
    signature::{ECDSA_P256_SHA256_FIXED, UnparsedPublicKey},
};
use axum::{
    Json, Router,
    extract::{Path, State},
    http::{StatusCode, header::LOCATION},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use huxflux_kernel::Token;
use rcgen::{
    BasicConstraints, CertificateParams, CertificateSigningRequestParams, DnType, IsCa, Issuer, KeyPair,
};
use rustls::{
    ClientConfig, DigitallySignedStruct, Error, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::aws_lc_rs::default_provider,
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsConnector;
use x509_parser::{oid_registry::Oid, parse_x509_certificate};

const CHALLENGE: &[u8] = b"acme-tls/1";

/// Gives out certificates with ACME, after a look at the name with TLS-ALPN-01, as an issuer on the internet does.
pub struct CertificateIssuer {
    pub directory: String,
    /// What has to be trusted to accept its certificates.
    pub certificate: String,
    state: Arc<Issuing>,
}

struct Issuing {
    url: String,
    signer: Issuer<'static, KeyPair>,
    now: Mutex<Now>,
}

#[derive(Default)]
struct Now {
    /// Where every name leads.
    leads_to: Option<SocketAddr>,
    is_limited: bool,
    /// Days from today, of the next certificates.
    valid: Option<(i64, i64)>,
    nonces: HashSet<String>,
    keys: Vec<Value>,
    orders: Vec<Order>,
}

#[derive(Clone)]
struct Order {
    account: usize,
    name: String,
    token: String,
    problem: Option<String>,
    is_checked: bool,
    chain: Option<String>,
}

impl CertificateIssuer {
    pub async fn start() -> Self {
        let mut params = CertificateParams::default();
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.distinguished_name.push(DnType::CommonName, "Test issuer");
        let key = KeyPair::generate().unwrap();
        let certificate = params.self_signed(&key).unwrap().pem();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let signer = Issuer::new(params, key);
        let state = Arc::new(Issuing { url: url.clone(), signer, now: Mutex::default() });
        let app = Router::new()
            .route("/directory", get(directory))
            .route("/nonce", get(async |State(state): State<Arc<Issuing>>| state.reply(200, &Value::Null)))
            .route("/{what}", post(first))
            .route("/{what}/{order}", post(about_order))
            .with_state(Arc::clone(&state));
        tokio::spawn(async move { axum::serve(listener, app).await });
        Self { directory: format!("{url}/directory"), certificate, state }
    }

    /// Every name leads there, as if DNS said so.
    pub fn names_lead_to(&self, address: SocketAddr) {
        self.state.now().leads_to = Some(address);
    }

    pub fn set_limited(&self, is_limited: bool) {
        self.state.now().is_limited = is_limited;
    }

    /// How many days ago the next certificates start, and in how many they end.
    pub fn set_valid(&self, days_ago: i64, days: i64) {
        self.state.now().valid = Some((-days_ago, days));
    }

    /// How often somebody asked for a certificate.
    pub fn orders(&self) -> usize {
        self.state.now().orders.len()
    }

    pub fn accounts(&self) -> usize {
        self.state.now().keys.len()
    }
}

async fn directory(State(state): State<Arc<Issuing>>) -> Json<Value> {
    let at = |path: &str| format!("{}/{path}", state.url);
    Json(json!({ "newNonce": at("nonce"), "newAccount": at("account"), "newOrder": at("order") }))
}

fn decode(value: &Value) -> Vec<u8> {
    BASE64_URL_SAFE_NO_PAD.decode(value.as_str().unwrap()).unwrap()
}

impl Issuing {
    fn now(&self) -> MutexGuard<'_, Now> {
        self.now.lock().unwrap()
    }

    fn reply(&self, status: u16, content: &Value) -> Response {
        let nonce = Token::generate("nonce").unwrap().reveal().to_owned();
        self.now().nonces.insert(nonce.clone());
        let status = StatusCode::from_u16(status).unwrap();
        (status, [("replay-nonce", nonce)], Json(content.clone())).into_response()
    }

    fn refuse(&self, status: u16, kind: &str, detail: &str) -> Response {
        let kind = format!("urn:ietf:params:acme:error:{kind}");
        self.reply(status, &json!({ "type": kind, "detail": detail, "status": status }))
    }

    /// Checks the signature. Returns the number of the account and what was asked.
    fn open(&self, path: &str, signed: &Value) -> (usize, Value) {
        let header: Value = serde_json::from_slice(&decode(&signed["protected"])).unwrap();
        assert_eq!(header["url"], format!("{}{path}", self.url));
        let mut now = self.now();
        assert!(now.nonces.remove(header["nonce"].as_str().unwrap()), "each nonce works once");
        let number = if let Some(id) = header["kid"].as_str() {
            id.rsplit('/').next().unwrap().parse().unwrap()
        } else {
            let known = now.keys.iter().position(|key| *key == header["jwk"]);
            known.unwrap_or_else(|| {
                now.keys.push(header["jwk"].clone());
                now.keys.len() - 1
            })
        };
        let key = &now.keys[number];
        let point = [&[4][..], &decode(&key["x"]), &decode(&key["y"])].concat();
        let text =
            format!("{}.{}", signed["protected"].as_str().unwrap(), signed["payload"].as_str().unwrap());
        let key = UnparsedPublicKey::new(&ECDSA_P256_SHA256_FIXED, point);
        key.verify(text.as_bytes(), &decode(&signed["signature"])).unwrap();
        (number, serde_json::from_slice(&decode(&signed["payload"])).unwrap_or_default())
    }

    fn show(&self, number: usize, order: &Order) -> Value {
        let at = |what: &str| format!("{}/{what}/{number}", self.url);
        let status = match order {
            Order { chain: Some(_), .. } => "valid",
            Order { problem: Some(_), .. } => "invalid",
            Order { is_checked: true, .. } => "ready",
            _ => "pending",
        };
        let mut shown = json!({
            "status": status, "authorizations": [at("authorization")], "finalize": at("finalize"),
            "identifiers": [{ "type": "dns", "value": order.name }],
        });
        if order.chain.is_some() {
            shown["certificate"] = at("certificate").into();
        }
        shown
    }

    /// The digest that the certificate at this name must have (RFC 8737).
    fn expected(&self, order: &Order) -> Vec<u8> {
        let key = self.now().keys[order.account].clone();
        let thumb = format!(
            r#"{{"crv":"P-256","kty":"EC","x":"{}","y":"{}"}}"#,
            key["x"].as_str().unwrap(),
            key["y"].as_str().unwrap()
        );
        let thumb = BASE64_URL_SAFE_NO_PAD.encode(digest(&SHA256, thumb.as_bytes()));
        digest(&SHA256, format!("{}.{thumb}", order.token).as_bytes()).as_ref().to_vec()
    }

    async fn check(&self, order: &Order) -> Result<(), String> {
        let to = self.now().leads_to.ok_or("the name leads nowhere")?;
        let shown = look(to, &order.name).await.map_err(|error| error.to_string())?;
        let (_, certificate) = parse_x509_certificate(&shown).map_err(|error| error.to_string())?;
        let id = Oid::from(&[1, 3, 6, 1, 5, 5, 7, 1, 31]).unwrap();
        let found = certificate.get_extension_unique(&id).ok().flatten().ok_or("no acmeIdentifier")?;
        // A string of 32 bytes inside.
        let is_right = found.critical && found.value[2..] == self.expected(order);
        if is_right { Ok(()) } else { Err("the wrong acmeIdentifier".into()) }
    }

    fn sign(&self, request: &[u8]) -> String {
        let mut request = CertificateSigningRequestParams::from_der(&request.to_vec().into()).unwrap();
        let (from, until) = self.now().valid.unwrap_or((-1, 90));
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let (now, day) = (rcgen::date_time_ymd(1970, 1, 1) + now, Duration::from_hours(24));
        let shift = |days: i64| {
            let by = day * u32::try_from(days.abs()).unwrap();
            if days < 0 { now - by } else { now + by }
        };
        (request.params.not_before, request.params.not_after) = (shift(from), shift(until));
        request.signed_by(&self.signer).unwrap().pem()
    }
}

/// The certificate that the name shows when it is asked with the protocol for this.
async fn look(to: SocketAddr, name: &str) -> std::io::Result<CertificateDer<'static>> {
    let config = ClientConfig::builder_with_provider(Arc::new(default_provider()));
    let config = config.with_safe_default_protocol_versions().unwrap().dangerous();
    let mut config = config.with_custom_certificate_verifier(Arc::new(Anything)).with_no_client_auth();
    config.alpn_protocols = vec![CHALLENGE.to_vec()];
    let name = ServerName::try_from(name.to_owned()).unwrap();
    let io = TlsConnector::from(Arc::new(config)).connect(name, TcpStream::connect(to).await?).await?;
    let connection = io.get_ref().1;
    if connection.alpn_protocol() != Some(CHALLENGE) {
        return Err(std::io::Error::other("another protocol"));
    }
    Ok(connection.peer_certificates().unwrap()[0].clone())
}

async fn first(
    State(state): State<Arc<Issuing>>,
    Path(what): Path<String>,
    Json(signed): Json<Value>,
) -> Response {
    let (account, asked) = state.open(&format!("/{what}"), &signed);
    if what == "account" {
        assert_eq!(asked["termsOfServiceAgreed"], true);
        let mut response = state.reply(201, &json!({ "status": "valid" }));
        let id = format!("{}/account/{account}", state.url);
        response.headers_mut().insert(LOCATION, id.parse().unwrap());
        return response;
    }
    let (order, number) = {
        let mut now = state.now();
        let name = asked["identifiers"][0]["value"].as_str().unwrap().to_owned();
        let token = Token::generate("challenge").unwrap().reveal().to_owned();
        let order = Order { account, name, token, problem: None, is_checked: false, chain: None };
        now.orders.push(order.clone());
        (order, now.orders.len() - 1)
    };
    if state.now().is_limited {
        return state.refuse(429, "rateLimited", "too many certificates already issued");
    }
    let mut response = state.reply(201, &state.show(number, &order));
    response.headers_mut().insert(LOCATION, format!("{}/order/{number}", state.url).parse().unwrap());
    response
}

async fn about_order(
    State(state): State<Arc<Issuing>>,
    Path((what, number)): Path<(String, usize)>,
    Json(signed): Json<Value>,
) -> Response {
    let (account, asked) = state.open(&format!("/{what}/{number}"), &signed);
    let mut order = state.now().orders[number].clone();
    assert_eq!(order.account, account);
    match what.as_str() {
        "challenge" => {
            match state.check(&order).await {
                Ok(()) => order.is_checked = true,
                Err(problem) => order.problem = Some(problem),
            }
            state.now().orders[number] = order.clone();
        }
        "finalize" if !order.is_checked => return state.refuse(403, "orderNotReady", "check the name first"),
        "finalize" => {
            order.chain = Some(state.sign(&decode(&asked["csr"])));
            state.now().orders[number] = order.clone();
        }
        "certificate" => {
            let nonce = state.reply(200, &Value::Null).headers()["replay-nonce"].clone();
            return ([("replay-nonce", nonce)], order.chain.unwrap()).into_response();
        }
        _ => {}
    }
    let status = match &order {
        Order { problem: Some(_), .. } => "invalid",
        Order { is_checked: true, .. } => "valid",
        _ => "pending",
    };
    let url = format!("{}/challenge/{number}", state.url);
    let mut challenge = json!({ "type": "tls-alpn-01", "url": url, "token": order.token, "status": status });
    let name = json!({ "type": "dns", "value": order.name });
    match what.as_str() {
        "challenge" => state.reply(200, &challenge),
        "authorization" => {
            if let Some(problem) = &order.problem {
                let kind = "urn:ietf:params:acme:error:unauthorized";
                challenge["error"] = json!({ "type": kind, "detail": problem });
            }
            state.reply(200, &json!({ "identifier": name, "status": status, "challenges": [challenge] }))
        }
        _ => state.reply(200, &state.show(number, &order)),
    }
}

/// The name can't have a real certificate yet.
#[derive(Debug)]
struct Anything;

impl ServerCertVerifier for Anything {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Ok(HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        default_provider().signature_verification_algorithms.supported_schemes()
    }
}
