mod authentication_link;
mod csrf_token;
mod refresh_error;

use crate::oauth::authentication_link::oauth_to_domain_authentication_link;
use crate::oauth::csrf_token::oauth_to_domain_csrf_token;
use crate::oauth::refresh_error::map_refresh_error;
use chrono::Utc;
use domain::ports::oauth::{OAuthError, OAuthPort, OAuthToken, UserInfoDto};
use domain_shared::authentication::{
    AccessToken, AuthenticationLink, ClientCallbackToken, CsrfToken, RefreshToken, UserGroup,
};
use oauth2::basic::{
    BasicClient, BasicErrorResponse, BasicRevocationErrorResponse, BasicTokenIntrospectionResponse,
    BasicTokenResponse,
};
use oauth2::url::Url;
use oauth2::{
    AuthUrl, AuthorizationCode, ClientId, ClientSecret, EndpointNotSet, EndpointSet, RedirectUrl,
    RequestTokenError, Scope, StandardRevocableToken, TokenResponse, TokenUrl,
};
use reqwest::Client as HttpClient;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::time::Duration;
use tracing::{error, instrument, warn};

#[derive(Clone, Debug)]
pub struct OAuthAdapterConfig {
    pub client_id: ClientId,
    pub client_secret: ClientSecret,
    pub tenant_id: TenantId,
    pub authentication_callback_url: Url,
}

pub struct OAuthAdapter {
    oauth_client: OAuthClient,
    http_client: HttpClient,
}

const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
const USER_INFO_URL: &str =
    "https://graph.microsoft.com/v1.0/me?$select=displayName,mail,userPrincipalName";
const USER_GROUPS_URL: &str = "https://graph.microsoft.com/v1.0/me/memberOf";

#[derive(Clone, Debug)]
pub struct TenantId(pub String);

pub type OAuthClient = oauth2::Client<
    BasicErrorResponse,
    BasicTokenResponse,
    BasicTokenIntrospectionResponse,
    StandardRevocableToken,
    BasicRevocationErrorResponse,
    EndpointSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointNotSet,
    EndpointSet,
>;

#[derive(Deserialize, Debug)]
struct UserInfoResponse {
    #[serde(rename = "displayName")]
    pub name: String,
    pub mail: Option<String>,
    #[serde(rename = "userPrincipalName")]
    pub user_principal_name: String,
}

#[derive(Deserialize, Debug)]
struct UserGroupResponse {
    pub value: Vec<UserGroup>,
    #[serde(rename = "@odata.nextLink")]
    pub next_link: Option<String>,
}

impl OAuthAdapter {
    #[instrument(level = "trace", skip_all)]
    pub fn new(config: &OAuthAdapterConfig) -> Self {
        let oauth_client = create_oauth_client(config);
        // Without a timeout, a single stuck request would stop the syncing of all users
        let http_client = HttpClient::builder()
            .timeout(REQUEST_TIMEOUT)
            .build()
            .expect("HTTP client should be created");

        Self {
            oauth_client,
            http_client,
        }
    }

    #[instrument(level = "trace", skip(self, access_token))]
    async fn get_from_graph<T: DeserializeOwned>(
        &self,
        url: &str,
        access_token: &AccessToken,
    ) -> Result<T, OAuthError> {
        let response = self
            .http_client
            .get(url)
            .bearer_auth(&access_token.0)
            .send()
            .await
            .map_err(|err| {
                warn!("Failed to send request to Microsoft Graph: {:?}", err);
                OAuthError::OAuthUnavailable
            })?;
        let status = response.status();
        let body = response.text().await.map_err(|err| {
            warn!("Failed to read response of Microsoft Graph: {:?}", err);
            OAuthError::OAuthUnavailable
        })?;

        if !status.is_success() {
            warn!(%status, body, "Microsoft Graph responded with an error");
            return Err(OAuthError::OAuthUnavailable);
        }

        serde_json::from_str(&body).map_err(|err| {
            warn!("Failed to parse response of Microsoft Graph: {:?}", err);
            OAuthError::OAuthUnavailable
        })
    }

    /// Microsoft Graph returns only the first 100 groups at once, the rest is on the next pages.
    #[instrument(level = "trace", skip(self, access_token))]
    async fn get_all_user_groups(
        &self,
        first_page_url: &str,
        access_token: &AccessToken,
    ) -> Result<Vec<UserGroup>, OAuthError> {
        let mut groups = Vec::new();
        let mut next_link = Some(first_page_url.to_string());

        while let Some(url) = next_link {
            let page: UserGroupResponse = self.get_from_graph(&url, access_token).await?;
            groups.extend(page.value);
            next_link = page.next_link;
        }

        Ok(groups)
    }
}

impl OAuthPort for OAuthAdapter {
    #[instrument(level = "debug", skip(self))]
    async fn create_authentication_link(&self) -> (AuthenticationLink, CsrfToken) {
        let (link, csrf_token) = self
            .oauth_client
            .authorize_url(oauth2::CsrfToken::new_random)
            .add_scope(Scope::new("User.read".to_string()))
            .add_scope(Scope::new("GroupMember.Read.All".to_string()))
            .add_scope(Scope::new("offline_access".to_string()))
            .url();

        (
            oauth_to_domain_authentication_link(link),
            oauth_to_domain_csrf_token(csrf_token),
        )
    }

    #[instrument(level = "debug", skip(self, client_callback_token))]
    async fn exchange_code_after_callback(
        &self,
        client_callback_token: ClientCallbackToken,
    ) -> domain::ports::oauth::Result<OAuthToken, OAuthError> {
        let token_result = self
            .oauth_client
            .exchange_code(AuthorizationCode::new(client_callback_token.0))
            .request_async(&self.http_client)
            .await
            .map_err(|err| match err {
                RequestTokenError::ServerResponse(_) => {
                    error!("OAuth exchange code after callback failed: {:?}", err,);
                    OAuthError::OAuthUnavailable
                }
                RequestTokenError::Request(err) => {
                    warn!("OAuth request failed with error: {:?}", err);
                    OAuthError::OAuthUnavailable
                }
                RequestTokenError::Parse(err, _) => {
                    warn!("OAuth request failed to parse response: {:?}", err);
                    OAuthError::OAuthUnavailable
                }
                RequestTokenError::Other(err) => {
                    warn!("Request failed with error: {:?}", err);
                    OAuthError::OAuthUnavailable
                }
            })?;

        let expires_at = Utc::now()
            + token_result
                .expires_in()
                .map(|d| d - Duration::from_secs(30))
                .unwrap_or(Duration::from_secs(300));

        let access_token = token_result.access_token().secret().clone();
        let refresh_token = token_result
            .refresh_token()
            .ok_or_else(|| {
                error!("OAuth response does not contain a refresh token");
                OAuthError::OAuthUnavailable
            })?
            .secret()
            .clone();

        Ok(OAuthToken {
            access_token: AccessToken(access_token),
            expires_at,
            refresh_token: RefreshToken(refresh_token),
        })
    }

    #[instrument(level = "debug", skip(self, oauth_token))]
    async fn refresh_token(
        &self,
        oauth_token: &OAuthToken,
    ) -> domain::ports::oauth::Result<OAuthToken, OAuthError> {
        let refresh_token = oauth2::RefreshToken::new(oauth_token.refresh_token.0.clone());
        let token_result = self
            .oauth_client
            .exchange_refresh_token(&refresh_token)
            .request_async(&self.http_client)
            .await
            .map_err(|e| match e {
                RequestTokenError::ServerResponse(err) => {
                    map_refresh_error(err.error(), err.error_description().map(String::as_str))
                }
                RequestTokenError::Request(err) => {
                    warn!("OAuth request failed with error: {:?}", err);
                    OAuthError::OAuthUnavailable
                }
                RequestTokenError::Parse(err, _) => {
                    warn!("OAuth request failed to parse response: {:?}", err);
                    OAuthError::OAuthUnavailable
                }
                RequestTokenError::Other(err) => {
                    warn!("Request failed with error: {:?}", err);
                    OAuthError::OAuthUnavailable
                }
            })?;

        let access_token = AccessToken(token_result.access_token().secret().clone());
        let expires_at = Utc::now()
            + token_result
                .expires_in()
                .map(|d| d - Duration::from_secs(30))
                .unwrap_or(Duration::from_secs(300));
        // The server does not have to issue a new refresh token, the old one stays valid then
        let refresh_token = token_result
            .refresh_token()
            .map(|token| RefreshToken(token.secret().clone()))
            .unwrap_or_else(|| oauth_token.refresh_token.clone());

        Ok(OAuthToken {
            access_token,
            expires_at,
            refresh_token,
        })
    }

    #[instrument(level = "debug", err, skip(self, access_token))]
    async fn get_user_info(
        &self,
        access_token: &AccessToken,
    ) -> domain::ports::oauth::Result<UserInfoDto, OAuthError> {
        let UserInfoResponse {
            name,
            mail,
            user_principal_name,
        } = self.get_from_graph(USER_INFO_URL, access_token).await?;
        let groups = self
            .get_all_user_groups(USER_GROUPS_URL, access_token)
            .await?;

        Ok(UserInfoDto {
            name,
            email: mail.unwrap_or(user_principal_name),
            groups,
        })
    }
}

#[instrument(level = "trace", skip(config))]
fn create_oauth_client(config: &OAuthAdapterConfig) -> OAuthClient {
    let auth_url = AuthUrl::new(format!(
        "https://login.microsoftonline.com/{}/oauth2/v2.0/authorize",
        config.tenant_id.0
    ))
    .unwrap();
    let token_url = TokenUrl::new(format!(
        "https://login.microsoftonline.com/{}/oauth2/v2.0/token",
        config.tenant_id.0
    ))
    .unwrap();
    BasicClient::new(config.client_id.clone())
        .set_client_secret(config.client_secret.clone())
        .set_auth_uri(auth_url)
        .set_token_uri(token_url)
        .set_redirect_uri(RedirectUrl::from_url(
            config.authentication_callback_url.clone(),
        ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    fn adapter() -> OAuthAdapter {
        OAuthAdapter::new(&OAuthAdapterConfig {
            client_id: ClientId::new("client".to_string()),
            client_secret: ClientSecret::new("secret".to_string()),
            tenant_id: TenantId("tenant".to_string()),
            authentication_callback_url: Url::parse("http://localhost/oauth/callback").unwrap(),
        })
    }

    /// Serves the given responses one by one, returns the URL to request.
    async fn serve(responses: Vec<(&'static str, String)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());

        let next_link = format!("{url}/next");
        tokio::spawn(async move {
            for (status, body) in responses {
                let body = body.replace("{next_link}", &next_link);
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut request = [0; 4096];
                let _ = stream.read(&mut request).await.unwrap();
                let response = format!(
                    "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len(),
                );
                stream.write_all(response.as_bytes()).await.unwrap();
            }
        });

        url
    }

    #[tokio::test]
    async fn reads_groups_from_all_pages() {
        let url = serve(vec![
            (
                "200 OK",
                r##"{
                    "@odata.nextLink": "{next_link}",
                    "value": [
                        {"@odata.type": "#microsoft.graph.group", "id": "1", "displayName": "Team", "mail": "team@ssps.cz"},
                        {"@odata.type": "#microsoft.graph.administrativeUnit", "id": "2", "displayName": null}
                    ]
                }"##
                .to_string(),
            ),
            (
                "200 OK",
                r#"{"value": [{"id": "3", "displayName": "1A", "mail": "1A@ssps.cz"}]}"#.to_string(),
            ),
        ])
        .await;

        let groups = adapter()
            .get_all_user_groups(&url, &AccessToken("token".to_string()))
            .await
            .unwrap();

        let mails: Vec<_> = groups.iter().map(|group| group.mail.as_deref()).collect();
        assert_eq!(mails, [Some("team@ssps.cz"), None, Some("1A@ssps.cz")]);
    }

    #[tokio::test]
    async fn graph_error_is_not_an_empty_list_of_groups() {
        let url = serve(vec![(
            "429 Too Many Requests",
            r#"{"error": {"code": "TooManyRequests"}, "value": []}"#.to_string(),
        )])
        .await;

        let result = adapter()
            .get_all_user_groups(&url, &AccessToken("token".to_string()))
            .await;

        assert!(matches!(result, Err(OAuthError::OAuthUnavailable)));
    }
}
