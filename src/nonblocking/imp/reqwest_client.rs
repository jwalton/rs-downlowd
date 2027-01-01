use ::http::{HeaderMap, Method, Uri};
use bytes::Bytes;

use crate::{Error, maybe_async};

/// The reqwest client of a nonblocking downlowd client.
#[derive(Clone)]
pub enum ReqwestClient {
    /// A `reqwest::Client` with no middleware.
    Plain(reqwest::Client),
    /// A `reqwest::Client` inside a middleware stack.
    #[cfg(feature = "middleware")]
    Middleware(reqwest_middleware::ClientWithMiddleware),
}

impl Default for ReqwestClient {
    fn default() -> Self {
        Self::Plain(reqwest::Client::default())
    }
}

pub struct Response {
    inner: reqwest::Response,
}

impl maybe_async::Response for Response {
    fn status(&self) -> http::StatusCode {
        self.inner.status()
    }

    fn headers(&self) -> &HeaderMap {
        self.inner.headers()
    }

    async fn chunk(&mut self, _uri: &Uri) -> Result<Option<Bytes>, Error> {
        Ok(self.inner.chunk().await?)
    }
}

impl ReqwestClient {
    /// Send one request and convert a failure to an [`Error`].
    async fn send(
        &self,
        method: Method,
        url: &str,
        headers: HeaderMap,
    ) -> Result<reqwest::Response, Error> {
        match self {
            Self::Plain(client) => Ok(client.request(method, url).headers(headers).send().await?),
            #[cfg(feature = "middleware")]
            Self::Middleware(client) => client
                .request(method, url)
                .headers(headers)
                .send()
                .await
                .map_err(|err| match err {
                    reqwest_middleware::Error::Reqwest(err) => err.into(),
                    // A middleware error has no URL and its type is unknown. It becomes a network
                    // error so that the download retries it. `{:#}` keeps the chain of causes.
                    reqwest_middleware::Error::Middleware(err) => Error::Network {
                        uri: url.to_string(),
                        cause: format!("{err:#}"),
                    },
                }),
        }
    }
}

impl maybe_async::Client for ReqwestClient {
    type Response = Response;

    async fn request(
        &self,
        method: Method,
        uri: &Uri,
        headers: HeaderMap,
    ) -> (Option<Uri>, Result<Self::Response, crate::Error>) {
        let url = uri.to_string();

        // Reqwest follows redirect automatically.
        let response = match self.send(method, &url, headers).await {
            Ok(r) => r,
            Err(e) => {
                return (None, Err(e));
            }
        };

        let response_url = response.url().as_str();
        let returned_uri = if response_url == url {
            None
        } else {
            response_url.parse::<Uri>().ok()
        };

        (returned_uri, Ok(Response { inner: response }))
    }
}

impl From<reqwest::Error> for Error {
    fn from(value: reqwest::Error) -> Self {
        if value.is_redirect() {
            Error::BadRedirect {
                reason: "too many redirects",
            }
        } else {
            Error::Network {
                uri: value.url().map(ToString::to_string).unwrap_or_default(),
                cause: value.without_url().to_string(),
            }
        }
    }
}
