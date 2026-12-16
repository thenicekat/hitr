//! A fixed resource and trusted OAuth origins per provider. Paths and issuer
//! identifiers come from live discovery. Nothing here registers on startup.
use super::{
    api::INPUT,
    client::NETWORK,
    oauth::{self, TokenOptions},
    pkce::{Flow, REDIRECT},
    *,
};
use url::Url;

const METADATA: &str =
    "Couldn’t verify the provider’s OAuth settings. Check service availability or contact your administrator.";
const REGISTRATION: &str =
    "Public client registration unavailable. Ask your administrator for a registered desktop client ID.";

struct Origins {
    issuer: &'static str,
    authorize: &'static str,
    token: &'static str,
    registration: &'static str,
}
impl Origins {
    fn same(host: &'static str) -> Self {
        Self {
            issuer: host,
            authorize: host,
            token: host,
            registration: host,
        }
    }
}
struct Service {
    url: &'static str,
    origins: Origins,
    read: &'static str,
    write: &'static str,
}
pub(super) fn endpoint(provider: Provider) -> Result<&'static str, &'static str> {
    service(provider).map(|s| s.url).ok_or(INPUT)
}
fn service(provider: Provider) -> Option<Service> {
    use Provider::*;
    Some(match provider {
        Grafana => Service {
            url: "https://mcp.grafana.com/mcp",
            origins: Origins::same("mcp.grafana.com"),
            read: "grafana:read grafana:query",
            write: "grafana:write",
        },
        Notion => Service {
            url: "https://mcp.notion.com/mcp",
            origins: Origins::same("mcp.notion.com"),
            read: "default",
            write: "",
        },
        Linear => Service {
            url: "https://mcp.linear.app/mcp",
            origins: Origins::same("mcp.linear.app"),
            read: "read",
            write: "write",
        },
        Canva => Service {
            url: "https://mcp.canva.com/mcp",
            origins: Origins::same("mcp.canva.com"),
            read: "profile:read design:meta:read design:content:read folder:read asset:read comment:read",
            write: "design:content:write folder:write asset:write comment:write",
        },
        Dropbox => Service {
            url: "https://mcp.dropbox.com/mcp",
            origins: Origins{token:"api.dropboxapi.com",..Origins::same("www.dropbox.com")},
            read: "account_info.read files.content.read files.metadata.read sharing.read",
            write: "files.content.write files.metadata.write",
        },
        Stripe => Service {
            url: "https://mcp.stripe.com",
            origins: Origins::same("access.stripe.com"),
            read: "mcp",
            write: "",
        },
        Atlassian => Service {
            url: "https://mcp.atlassian.com/v2/mcp",
            origins: Origins::same("auth.atlassian.com"),
            read: "read:me read:account offline_access read:jira:agent-interface search:jira:agent-interface read:confluence:agent-interface search:confluence:agent-interface",
            write: "write:jira:agent-interface write:confluence:agent-interface",
        },
        Vercel => Service {
            url: "https://mcp.vercel.com",
            origins: Origins{token:"api.vercel.com",registration:"api.vercel.com",..Origins::same("vercel.com")},
            read: "openid offline_access",
            write: "",
        },
        Monday => Service {
            url: "https://mcp.monday.com/mcp",
            origins: Origins::same("auth.monday.com"),
            read: "",
            write: "",
        },
        Airtable => Service {
            url: "https://mcp.airtable.com/mcp",
            origins: Origins::same("airtable.com"),
            read: "data.records:read schema.bases:read data.recordComments:read workspacesAndBases:read",
            write: "data.records:write data.recordComments:write",
        },
        ClickUp => Service {
            url: "https://mcp.clickup.com/mcp",
            origins: Origins::same("mcp.clickup.com"),
            read: "read",
            write: "write",
        },
        Webflow => Service {
            url: "https://mcp.webflow.com/mcp",
            origins: Origins::same("mcp.webflow.com"),
            read: "",
            write: "",
        },
        Wix => Service {
            url: "https://mcp.wix.com/mcp",
            origins: Origins::same("mcp.wix.com"),
            read: "offline_access",
            write: "",
        },
        Amplitude => Service {
            url: "https://mcp.amplitude.com/mcp",
            origins: Origins::same("mcp.amplitude.com"),
            read: "all:read offline_access",
            write: "all:write",
        },
        PostHog => Service {
            url: "https://mcp.posthog.com/mcp",
            origins: Origins::same("oauth.posthog.com"),
            read: "project:read query:read insight:read feature_flag:read",
            write: "insight:write feature_flag:write",
        },
        Netlify => Service {
            url: "https://mcp.netlify.com/mcp",
            origins: Origins::same("mcp.netlify.com"),
            read: "offline_access read",
            write: "write",
        },
        Klaviyo => Service {
            url: "https://mcp.klaviyo.com/mcp",
            origins: Origins::same("mcp.klaviyo.com"),
            read: "",
            write: "",
        },
        Fireflies => Service {
            url: "https://api.fireflies.ai/mcp",
            origins: Origins::same("api.fireflies.ai"),
            read: "profile askfred.read",
            write: "askfred.write meetings.upload",
        },
        Todoist => Service {
            url: "https://ai.todoist.net/mcp",
            origins: Origins::same("todoist.com"),
            read: "data:read_write",
            write: "",
        },
        Granola => Service {
            url: "https://mcp.granola.ai/mcp",
            origins: Origins::same("mcp-auth.granola.ai"),
            read: "mcp offline_access",
            write: "",
        },
        Semrush => Service {
            url: "https://mcp.semrush.com/v2/mcp",
            origins: Origins{authorize:"api.semrush.com",token:"api.semrush.com",registration:"api.semrush.com",..Origins::same("oauth.semrush.com")},
            read: "mcp.access offline_access",
            write: "",
        },
        _=>return None,
    })
}

fn verified(value: &Value, host: &str) -> Result<String, &'static str> {
    let raw = value.as_str().ok_or(METADATA)?;
    let url = Url::parse(raw).map_err(|_| METADATA)?;
    if url.scheme() != "https"
        || url.host_str() != Some(host)
        || url.port().is_some()
        || url.password().is_some()
        || !url.username().is_empty()
        || url.fragment().is_some()
        || url.query().is_some()
    {
        return Err(METADATA);
    }
    Ok(raw.into())
}

fn well_known(raw: &str, kind: &str) -> Result<String, &'static str> {
    let url = Url::parse(raw).map_err(|_| METADATA)?;
    Ok(format!(
        "{}/.well-known/oauth-{kind}{}",
        url.origin().ascii_serialization(),
        url.path().trim_end_matches('/')
    ))
}

fn supports(list: &Value, key: &str) -> bool {
    list.as_array().is_some_and(|a| a.iter().any(|v| v == key))
}

async fn get(http: &reqwest::Client, url: String) -> Result<Value, &'static str> {
    let response = http.get(url).send().await.map_err(|_| NETWORK)?;
    if response.status() == 429 {
        return Err(api::RATE);
    }
    oauth::json_response(response, METADATA).await
}

type Prepared = (Flow, Option<(String, Value)>);

struct Discovery {
    resource: String,
    issuer: String,
    metadata: Value,
}

impl Service {
    fn resource(&self, doc: &Value) -> Result<(String, String), &'static str> {
        let resource = doc["resource"].as_str().ok_or(METADATA)?;
        let url = Url::parse(self.url).map_err(|_| METADATA)?;
        let expected = if url.host_str() == Some("mcp.airtable.com") {
            "https://mcp.airtable.com"
        } else {
            self.url
        };
        if resource.trim_end_matches('/') != expected {
            return Err(METADATA);
        }
        Ok((
            resource.into(),
            verified(&doc["authorization_servers"][0], self.origins.issuer)?,
        ))
    }

    async fn discover(&self, http: &reqwest::Client) -> Result<Discovery, &'static str> {
        let doc = get(http, well_known(self.url, "protected-resource")?).await?;
        let (resource, issuer) = self.resource(&doc)?;
        let metadata = get(http, well_known(&issuer, "authorization-server")?).await?;
        Ok(Discovery {
            resource,
            issuer,
            metadata,
        })
    }

    fn prepare(&self, d: Discovery, options: BrowserOptions) -> Result<Prepared, &'static str> {
        let a = d.metadata;
        if a["issuer"] != d.issuer
            || !supports(&a["code_challenge_methods_supported"], "S256")
            || !supports(&a["token_endpoint_auth_methods_supported"], "none")
        {
            return Err(METADATA);
        }
        let scopes = if options.write && !self.write.is_empty() {
            format!("{} {}", self.read, self.write)
        } else {
            self.read.into()
        };
        let flow = Flow {
            authorize: verified(&a["authorization_endpoint"], self.origins.authorize)?,
            endpoint: verified(&a["token_endpoint"], self.origins.token)?,
            client_id: options.client_id,
            slack: false,
            scopes,
            options: TokenOptions {
                resource: Some(d.resource),
                secret: None,
            },
            issuer: (a["authorization_response_iss_parameter_supported"] == true)
                .then_some(d.issuer),
        };
        if !flow.client_id.is_empty() {
            validate_client(&flow.client_id)?;
            if flow.client_id.starts_with("https://")
                && a["client_id_metadata_document_supported"] != true
            {
                return Err(REGISTRATION);
            }
            return Ok((flow, None));
        }
        if !options.register {
            return Err(REGISTRATION);
        }
        let registration = verified(&a["registration_endpoint"], self.origins.registration)
            .map_err(|_| REGISTRATION)?;
        let mut grants = vec!["authorization_code"];
        if supports(&a["grant_types_supported"], "refresh_token") {
            grants.push("refresh_token");
        }
        let mut body = json!({"client_name":"HITR","redirect_uris":[REDIRECT],
          "grant_types":grants,"response_types":["code"],"token_endpoint_auth_method":"none"});
        if !flow.scopes.is_empty() {
            body["scope"] = json!(flow.scopes);
        }
        Ok((flow, Some((registration, body))))
    }
}

fn validate_client(id: &str) -> Result<(), &'static str> {
    if id.is_empty() || id.len() > 1024 || !id.bytes().all(|b| b.is_ascii_graphic()) {
        return Err(REGISTRATION);
    }
    Ok(())
}

async fn register(http: &reqwest::Client, url: &str, body: &Value) -> Result<String, &'static str> {
    let response = http
        .post(url)
        .json(body)
        .send()
        .await
        .map_err(|_| NETWORK)?;
    if response.status() == 429 {
        return Err(api::RATE);
    }
    let doc = oauth::json_response(response, REGISTRATION).await?;
    if doc
        .get("token_endpoint_auth_method")
        .is_some_and(|m| m != "none")
        || !doc["client_secret"].is_null()
    {
        return Err(REGISTRATION);
    }
    let id = doc["client_id"].as_str().ok_or(REGISTRATION)?;
    validate_client(id)?;
    Ok(id.into())
}

pub(super) const DRIVE: &str = "https://drivemcp.googleapis.com/mcp/v1self";

// Google requires a registered AI client. The self endpoint supports clients
// without form elicitation, and Google restricts the available operations.
fn google(
    provider: Provider,
    options: BrowserOptions,
    secret: secrecy::SecretString,
) -> Result<(&'static str, Flow), &'static str> {
    use Provider::*;
    let (url, read, write) = match provider {
        Gmail => (
            "https://gmailmcp.googleapis.com/mcp/v1self",
            "gmail.readonly",
            "gmail.compose gmail.modify",
        ),
        GoogleCalendar => (
            "https://calendarmcp.googleapis.com/mcp/v1self",
            "calendar.calendarlist.readonly calendar.events.freebusy calendar.events.readonly",
            "calendar.events",
        ),
        GoogleDrive if options.editors => (
            DRIVE,
            "drive.readonly documents.readonly spreadsheets.readonly presentations.readonly",
            "drive.file documents spreadsheets presentations",
        ),
        GoogleDrive => (DRIVE, "drive.readonly", "drive.file"),
        _ => return Err(INPUT),
    };
    validate_client(&options.client_id)?;
    if !options.client_id.ends_with(".apps.googleusercontent.com") {
        return Err("Check your Google desktop OAuth client ID.");
    }
    let scopes = read
        .split_whitespace()
        .chain(write.split_whitespace().filter(|_| options.write))
        .map(|s| format!("https://www.googleapis.com/auth/{s}"))
        .collect::<Vec<_>>()
        .join(" ");
    Ok((
        url,
        Flow {
            client_id: options.client_id,
            scopes,
            slack: false,
            issuer: None,
            authorize: "https://accounts.google.com/o/oauth2/v2/auth".into(),
            endpoint: "https://oauth2.googleapis.com/token".into(),
            options: TokenOptions {
                resource: None,
                secret: Some(secret),
            },
        },
    ))
}

// Public registration IDs are reusable for this process and grant no access.
// Keep registrations for different issuers and scope sets separate.
#[derive(Default)]
pub(super) struct Registrations(Mutex<BTreeMap<(String, String), String>>);

impl Registrations {
    async fn resolve(
        &self,
        http: &reqwest::Client,
        issuer: String,
        url: &str,
        body: &Value,
    ) -> Result<String, &'static str> {
        let key = (
            issuer,
            body["scope"].as_str().unwrap_or_default().to_owned(),
        );
        if let Some(id) = self.0.lock().unwrap().get(&key).cloned() {
            return Ok(id);
        }
        let id = register(http, url, body).await?;
        self.0.lock().unwrap().insert(key, id.clone());
        Ok(id)
    }
}

pub(super) async fn connect(
    registrations: &Registrations,
    provider: Provider,
    app: &tauri::AppHandle,
    mut options: BrowserOptions,
) -> Result<Session, &'static str> {
    let http = Client::http()?;
    let editors = provider == Provider::GoogleDrive && options.editors;
    let (url, flow) = if let Some(service) = service(provider) {
        let d = service.discover(&http).await?;
        if options.client_id.is_empty()
            && d.metadata["client_id_metadata_document_supported"] == true
        {
            options.client_id = std::env::var("HITR_MCP_CLIENT_METADATA_URL").unwrap_or_default();
        }
        let issuer = d.issuer.clone();
        let (mut flow, registration) = service.prepare(d, options)?;
        if let Some((url, body)) = registration {
            flow.client_id = registrations.resolve(&http, issuer, &url, &body).await?;
        }
        (service.url, flow)
    } else {
        let secret=std::env::var("HITR_GOOGLE_CLIENT_SECRET").ok().filter(|s|!s.is_empty())
            .ok_or("Google sign-in needs the desktop OAuth client secret configured by your HITR administrator.")?;
        google(provider, options, secret.into())?
    };
    let credentials = flow.login(app, &http).await?;
    let client = Client::hosted(http, credentials, url);
    if editors {
        Session::workspace(client.workspace()).await
    } else {
        Session::hosted(provider, client).await
    }
}

#[cfg(test)]
mod tests;
pub(super) fn client_id(provider: Provider) -> Option<String> {
    let key = match provider {
        Provider::Gmail | Provider::GoogleDrive | Provider::GoogleCalendar => "GOOGLE".to_owned(),
        Provider::OutlookEmail | Provider::OutlookCalendar => "MICROSOFT".to_owned(),
        _ => provider.key().to_ascii_uppercase(),
    };
    std::env::var(format!("HITR_{key}_CLIENT_ID"))
        .ok()
        .filter(|v| !v.trim().is_empty())
}

pub(super) fn write_scope(provider: Provider) -> bool {
    service(provider).is_none_or(|s| !s.write.is_empty())
}
