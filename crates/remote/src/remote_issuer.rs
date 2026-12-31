//! Gets certificates for the hub's web address with ACME (RFC 8555). The key never leaves the hub.

use std::{pin::Pin, sync::Arc, time::Duration};

use axum::{
    body::Bytes,
    http::{self, Request},
};
use http_body_util::{BodyExt, Full};
use huxflux_kernel::{Error, Result};
use instant_acme::{
    Account, AccountCredentials, AuthorizationStatus, BodyWrapper, BytesResponse, ChallengeType, HttpClient,
    Identifier, NewAccount, NewOrder, OrderStatus, RetryPolicy,
};
use rcgen::{CertificateParams, CustomExtension, DistinguishedName, KeyPair};
use reqwest::Client;
use rustls::{
    ServerConfig,
    crypto::aws_lc_rs::{default_provider, sign::any_supported_type},
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, pem::PemObject},
    sign::{CertifiedKey, SingleCertAndKey},
    version::TLS13,
};
use url::Url;
use x509_parser::prelude::{GeneralName, parse_x509_certificate};

use crate::remote_outside_model::{CHALLENGE, Certificate, Doorway, Issued};

const PATIENCE: Duration = Duration::from_secs(30);
/// An issuer looks from several places, and may take its time.
const TO_CHECK: RetryPolicy = RetryPolicy::new().timeout(Duration::from_secs(90));

type Acme<T> = Result<T, instant_acme::Error>;

/// The hub's own client, which uses the system's proxy and what this computer trusts.
struct Http(Client);

impl HttpClient for Http {
    fn request(
        &self,
        request: Request<BodyWrapper<Bytes>>,
    ) -> Pin<Box<dyn Future<Output = Acme<BytesResponse>> + Send>> {
        let http = self.0.clone();
        Box::pin(async move {
            let failed = |error: reqwest::Error| instant_acme::Error::Other(Box::new(error));
            let (parts, body) = request.into_parts();
            let Ok(body) = body.collect().await;
            let body = body.to_bytes();
            let asked = http.request(parts.method, parts.uri.to_string()).headers(parts.headers);
            let answer = asked.body(body).timeout(PATIENCE).send().await.map_err(failed)?;
            let mut response = http::Response::new(Full::default());
            *response.status_mut() = answer.status();
            *response.headers_mut() = answer.headers().clone();
            *response.body_mut() = Full::new(answer.bytes().await.map_err(failed)?);
            Ok(response.into())
        })
    }
}

fn server(key: CertifiedKey, protocol: &[u8]) -> Result<ServerConfig> {
    let config = ServerConfig::builder_with_provider(Arc::new(default_provider()));
    let config = config.with_protocol_versions(&[&TLS13]).map_err(Error::internal)?.with_no_client_auth();
    let mut config = config.with_cert_resolver(Arc::new(SingleCertAndKey::from(key)));
    config.alpn_protocols = vec![protocol.to_vec()];
    Ok(config)
}

/// Fails if the key is another one.
pub(crate) fn serve_with(issued: &Issued) -> Result<Arc<ServerConfig>> {
    let chain = CertificateDer::pem_slice_iter(issued.chain.as_bytes()).collect::<Result<_, _>>();
    let key = PrivateKeyDer::from_pem_slice(issued.key.as_bytes()).map_err(Error::internal)?;
    let key = CertifiedKey::from_der(chain.map_err(Error::internal)?, key, &default_provider());
    server(key.map_err(Error::internal)?, b"http/1.1").map(Arc::new)
}

/// What shows the issuer that the name leads to this hub (RFC 8737).
fn challenge(name: &str, digest: &[u8]) -> Result<Arc<ServerConfig>> {
    let mut params = CertificateParams::new([name.to_owned()]).map_err(Error::internal)?;
    params.custom_extensions = vec![CustomExtension::new_acme_identifier(digest)];
    let key = KeyPair::generate().map_err(Error::internal)?;
    let certificate = params.self_signed(&key).map_err(Error::internal)?;
    let key = any_supported_type(&PrivatePkcs8KeyDer::from(key.serialize_der()).into());
    // Without the usual look at the certificate, which refuses the unusual part of this one.
    let key = CertifiedKey::new(vec![certificate.der().clone()], key.map_err(Error::internal)?);
    server(key, CHALLENGE).map(Arc::new)
}

/// Fails if it isn't for this name.
pub(crate) fn read_certificate(chain: &str, name: &str) -> Result<Certificate> {
    let unusable = || Error::invalid("unusable_certificate", "The issuer sent something else than we asked.");
    let first = CertificateDer::from_pem_slice(chain.as_bytes()).map_err(|_| unusable())?;
    let (_, read) = parse_x509_certificate(&first).map_err(|_| unusable())?;
    let names = read.subject_alternative_name().ok().flatten().ok_or_else(unusable)?;
    let is_ours = |found: &GeneralName<'_>| matches!(found, GeneralName::DNSName(found) if *found == name);
    if !names.value.general_names.iter().any(is_ours) {
        return Err(unusable());
    }
    let (from, ends) = (read.validity().not_before, read.validity().not_after);
    Ok(Certificate {
        serial: read.raw_serial_as_string().replace(':', ""),
        from_ms: from.timestamp() * 1000,
        ends_at_ms: ends.timestamp() * 1000,
    })
}

/// Why it didn't work, for the user.
pub(crate) struct Refused {
    pub(crate) reason: String,
    /// The issuer says that this was too often.
    pub(crate) is_limited: bool,
}

impl From<instant_acme::Error> for Refused {
    fn from(error: instant_acme::Error) -> Self {
        let is_limited = matches!(&error, instant_acme::Error::Api(problem)
            if problem.r#type.as_deref().is_some_and(|kind| kind.ends_with(":rateLimited")));
        Self { reason: format!("The issuer of certificates refused: {error}"), is_limited }
    }
}

impl From<Error> for Refused {
    fn from(error: Error) -> Self {
        tracing::debug!("while getting a certificate: {error}");
        Self { reason: error.message().to_owned(), is_limited: false }
    }
}

/// The hub's account at the issuer, and what to save if it is a new one. Making one accepts the issuer's terms.
pub(crate) async fn account(
    http: &Client,
    issuer: &Url,
    known: Option<&str>,
) -> Result<(Account, Option<String>), Refused> {
    let builder = Account::builder_with_http(Box::new(Http(http.clone())));
    if let Some(known) = known {
        let known: AccountCredentials = serde_json::from_str(known).map_err(Error::from)?;
        return Ok((builder.from_credentials(known).await?, None));
    }
    let new = NewAccount { contact: &[], terms_of_service_agreed: true, only_return_existing: false };
    let (account, credentials) = builder.create(&new, issuer.to_string(), None).await?;
    Ok((account, Some(serde_json::to_string(&credentials).map_err(Error::from)?)))
}

/// Gets a certificate with a new key. Meanwhile the issuer comes through `doorway`.
pub(crate) async fn order(account: &Account, name: &str, doorway: &Doorway) -> Result<Issued, Refused> {
    let mut order = account.new_order(&NewOrder::new(&[Identifier::Dns(name.to_owned())])).await?;
    let mut answering = Vec::new();
    let mut authorizations = order.authorizations();
    while let Some(authorization) = authorizations.next().await {
        let mut authorization = authorization?;
        if authorization.status == AuthorizationStatus::Valid {
            continue;
        }
        let asked = authorization.challenge(ChallengeType::TlsAlpn01);
        let mut asked = asked.ok_or_else(|| {
            Error::invalid(
                "no_challenge",
                "This issuer can't check names with TLS-ALPN-01, which a hub needs.",
            )
        })?;
        let digest = asked.key_authorization().digest().as_ref().to_vec();
        answering.push(doorway.answer_issuer(challenge(name, &digest)?));
        asked.set_ready().await?;
    }
    if order.poll_ready(&TO_CHECK).await? != OrderStatus::Ready {
        let mut why = "The issuer could not reach this hub through the relay on port 443.".to_owned();
        let mut authorizations = order.authorizations();
        while let Some(Ok(mut authorization)) = authorizations.next().await {
            let Ok(state) = authorization.refresh().await else { continue };
            if let Some(problem) = state.challenges.iter().find_map(|challenge| challenge.error.as_ref()) {
                why = format!("The issuer could not check the address: {problem}");
            }
        }
        return Err(Error::invalid("not_checked", why).into());
    }
    drop(answering);
    let key = KeyPair::generate().map_err(Error::internal)?;
    let mut params = CertificateParams::new([name.to_owned()]).map_err(Error::internal)?;
    params.distinguished_name = DistinguishedName::new();
    order.finalize_csr(params.serialize_request(&key).map_err(Error::internal)?.der()).await?;
    let chain = order.poll_certificate(&TO_CHECK).await?;
    let issued = Issued { about: read_certificate(&chain, name)?, chain, key: key.serialize_pem() };
    serve_with(&issued)?;
    Ok(issued)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_certificate_for_another_name_or_key_is_not_used() {
        let key = KeyPair::generate().unwrap();
        let params = CertificateParams::new(["one.example".to_owned()]).unwrap();
        let chain = params.self_signed(&key).unwrap().pem();
        let about = read_certificate(&chain, "one.example").unwrap();
        assert!(about.ends_at_ms > about.from_ms);
        for (chain, name) in [(&*chain, "two.example"), ("nothing", "one.example")] {
            assert_eq!(read_certificate(chain, name).unwrap_err().code(), "unusable_certificate");
        }
        let issued =
            |key: &KeyPair| Issued { about: about.clone(), chain: chain.clone(), key: key.serialize_pem() };
        assert!(serve_with(&issued(&key)).is_ok());
        assert!(serve_with(&issued(&KeyPair::generate().unwrap())).is_err());
    }
}
