//! Credentials, located by name and never written down.
//!
//! # The problem this module solves
//!
//! Two of the destinations in this directory talk to a remote service that
//! wants proof of who is calling: Google Cloud Storage wants a service
//! account, NATS wants a JWT, a token, or a password. None of those may live
//! in this repository, in a settings file, in a test fixture, or in a log
//! line — a secret that reaches any of those is a secret that reaches a code
//! review, a CI transcript, a backup, and eventually a search engine.
//!
//! So nothing here holds a credential at rest. A settings URI names a
//! *bucket* or a *subject*; the credential itself is looked up at run time
//! from an environment variable whose **name** is a constant in this file.
//! The value is read, handed straight to the client library, and never
//! formatted into anything a human or a log will see.
//!
//! # Why the lookup is a parameter and not `std::env::var`
//!
//! Every constructor here takes a `lookup` closure rather than reading the
//! process environment directly. Two reasons, and the second is the one that
//! decided it:
//!
//! * A test can then drive the precedence rules with a fake environment.
//! * In Rust 2024 `std::env::set_var` is `unsafe`, because another thread
//!   reading the environment while it is being mutated is undefined
//!   behaviour, and the test harness runs tests on many threads at once.
//!   A test that set a variable to check this logic would be both unsound
//!   and flaky. Injecting the lookup removes the need entirely.
//!
//! [`GcsCredentials::from_process_env`] and
//! [`NatsCredentials::from_process_env`] are the thin wrappers that pass the
//! real environment in, and they are the only places that touch it.
//!
//! # Rust notes for newcomers
//!
//! * `impl Fn(&str) -> Option<String>` in an argument position means "any
//!   closure or function taking a string slice and returning an optional
//!   `String`". The concrete type is chosen by the caller, so a test may pass
//!   a closure over a `HashMap` while production passes one over the process
//!   environment, and neither costs a heap allocation or a virtual call.
//! * [`Secret`] is a *newtype*: a one-field struct wrapping a `String` purely
//!   so the compiler can tell the two apart. That is what lets it hand-write
//!   `Debug` and `Display` to print `[redacted]`, so a `{:?}` anywhere in the
//!   crate — including one added years from now by someone who never read
//!   this file — cannot leak it.
//!
//! # Read next
//!
//! `gcs.rs` and `nats.rs`, which turn these enums into client configuration,
//! and `uri.rs`, which parses the destinations that need them.

use std::fmt;
use std::path::PathBuf;

use crate::error::{Error, Result};

/// The conventional variable naming a Google service account key file.
///
/// Every Google client library in every language reads this one, so a machine
/// already set up for `gcloud` or for another Google service needs no new
/// configuration to run a crawl.
pub const GOOGLE_APPLICATION_CREDENTIALS: &str = "GOOGLE_APPLICATION_CREDENTIALS";

/// The conventional variable naming a NATS credentials (`.creds`) file.
///
/// The NATS command-line tools read this name, so an operator who can already
/// run `nats pub` against a cluster can run a crawl against it unchanged.
pub const NATS_CREDS: &str = "NATS_CREDS";

/// A bare authentication token, for a server configured with one.
pub const NATS_TOKEN: &str = "NATS_TOKEN";

/// The user half of NATS username/password authentication.
pub const NATS_USER: &str = "NATS_USER";

/// The password half of NATS username/password authentication.
pub const NATS_PASSWORD: &str = "NATS_PASSWORD";

/// A string that must never be printed.
///
/// Wrapping a token or a password in this is what makes leaking it a
/// deliberate act: the only way to see the value is [`Secret::expose`], which
/// is easy to grep for, while `Debug` and `Display` — the two traits that
/// produce accidental leaks, through `{:?}` in a `tracing` field, a derived
/// `Debug` on some struct that happens to contain one, or a `format!` in an
/// error message — both print `[redacted]`.
///
/// Without it, `#[derive(Debug)]` on any struct holding the token would print
/// the token, and that derive is exactly what somebody adds without thinking.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    /// Wraps a value that must not be printed.
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// The value itself, for handing to a client library.
    ///
    /// Named `expose` rather than `get` or `as_str` so that a reviewer
    /// scanning a diff, or a `grep expose`, finds every place a secret leaves
    /// this type.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Secret([redacted])")
    }
}

impl fmt::Display for Secret {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("[redacted]")
    }
}

/// Reads one variable, treating blank as absent.
///
/// `NATS_TOKEN=` left over in a shell profile, or set to the empty string by
/// a deployment template whose value was never filled in, is not a token.
/// Passing it through would produce an authentication failure whose message
/// says the token was rejected, sending whoever reads it hunting for a wrong
/// token rather than a missing one.
fn present(lookup: &impl Fn(&str) -> Option<String>, name: &str) -> Option<String> {
    let value = lookup(name)?;
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// How a crawl proves who it is to Google Cloud Storage.
///
/// Deliberately only two arms. There is no variant holding a key, because a
/// key in a value here is a key that a `Debug` derive somewhere else can
/// print; the service account is always referred to by the path of the file
/// holding it, and only the Google client ever opens that file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GcsCredentials {
    /// A credentials file named by [`GOOGLE_APPLICATION_CREDENTIALS`].
    ///
    /// Usually a service account key, but the variable may equally name the
    /// `authorized_user` file `gcloud auth application-default login` writes;
    /// the Google client reads either, so the path is handed over as an
    /// application-credentials file rather than assumed to be one kind.
    ServiceAccountFile(PathBuf),
    /// Whatever ambient credentials the environment already provides.
    ///
    /// On a Compute Engine instance, in Cloud Run, or in GKE this is the
    /// metadata server; on a developer's machine it is whatever
    /// `gcloud auth application-default login` left behind. This is the arm
    /// that makes the common production case need no configuration at all,
    /// and it is why an absent variable is not an error.
    ApplicationDefault,
}

impl GcsCredentials {
    /// Chooses credentials from a lookup of environment variables.
    ///
    /// An explicit `GOOGLE_APPLICATION_CREDENTIALS` wins, because somebody
    /// who set it meant it; otherwise the ambient default is used, which is
    /// what makes the same binary work unchanged on a workstation and on a
    /// Google-managed instance.
    pub fn from_env(lookup: impl Fn(&str) -> Option<String>) -> Self {
        present(&lookup, GOOGLE_APPLICATION_CREDENTIALS).map_or(Self::ApplicationDefault, |path| {
            Self::ServiceAccountFile(PathBuf::from(path))
        })
    }

    /// Chooses credentials from the real process environment.
    #[must_use]
    pub fn from_process_env() -> Self {
        Self::from_env(|name| std::env::var(name).ok())
    }

    /// A phrase naming the mechanism, safe to log.
    ///
    /// Logging *which* mechanism was chosen is most of what makes an
    /// authentication failure diagnosable — "it used the metadata server when
    /// you expected your key file" is the usual answer — and none of it is
    /// sensitive. A path is not a secret; the file it names is, and that is
    /// never read here.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::ServiceAccountFile(path) => {
                format!("service account file {}", path.display())
            }
            Self::ApplicationDefault => "application default credentials".to_owned(),
        }
    }
}

/// How a crawl proves who it is to a NATS server.
///
/// `Debug` is derived and still safe, because the two arms that carry a value
/// carry it as a [`Secret`], whose own `Debug` prints `[redacted]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NatsCredentials {
    /// A `.creds` file named by [`NATS_CREDS`], holding a JWT and an nkey
    /// seed. The mechanism NATS itself documents first, and the only one
    /// whose secret never passes through this process's environment.
    CredentialsFile(PathBuf),
    /// A bare token from [`NATS_TOKEN`].
    Token(Secret),
    /// A user and password from [`NATS_USER`] and [`NATS_PASSWORD`].
    UserPassword {
        /// The user name. Not a secret, and useful in a log line.
        user: String,
        /// The password.
        password: Secret,
    },
    /// No credentials: an unauthenticated server, which is the usual case
    /// for a NATS running on a developer's own machine.
    Anonymous,
}

impl NatsCredentials {
    /// Chooses credentials from a lookup of environment variables.
    ///
    /// # Precedence, and why it is this way round
    ///
    /// Credentials file, then token, then user and password. The file wins
    /// because it is the strongest mechanism and the most deliberate: it has
    /// to be created, placed, and pointed at. A `NATS_TOKEN` left in a shell
    /// by an unrelated tool must not quietly outrank it and send the crawl to
    /// the server with the wrong identity — which fails, if you are lucky, and
    /// publishes into somebody else's account if you are not.
    ///
    /// # Errors
    ///
    /// Half of a user/password pair is an error rather than a silent fall
    /// back to anonymous, and the message names the **missing variable**,
    /// never the one that was set. A silent fall back is the failure mode
    /// worth spending an error on: the crawl connects to a permissive server,
    /// publishes everything as an anonymous client, and nothing says the
    /// password you carefully configured was ignored because its partner
    /// variable was misspelt.
    pub fn from_env(lookup: impl Fn(&str) -> Option<String>) -> Result<Self> {
        if let Some(path) = present(&lookup, NATS_CREDS) {
            return Ok(Self::CredentialsFile(PathBuf::from(path)));
        }
        if let Some(token) = present(&lookup, NATS_TOKEN) {
            return Ok(Self::Token(Secret::new(token)));
        }
        match (present(&lookup, NATS_USER), present(&lookup, NATS_PASSWORD)) {
            (Some(user), Some(password)) => Ok(Self::UserPassword {
                user,
                password: Secret::new(password),
            }),
            (Some(_), None) => Err(Error::Config(format!(
                "{NATS_USER} is set but {NATS_PASSWORD} is not; set both or neither"
            ))),
            (None, Some(_)) => Err(Error::Config(format!(
                "{NATS_PASSWORD} is set but {NATS_USER} is not; set both or neither"
            ))),
            (None, None) => Ok(Self::Anonymous),
        }
    }

    /// Chooses credentials from the real process environment.
    pub fn from_process_env() -> Result<Self> {
        Self::from_env(|name| std::env::var(name).ok())
    }

    /// A phrase naming the mechanism, safe to log.
    #[must_use]
    pub fn describe(&self) -> String {
        match self {
            Self::CredentialsFile(path) => format!("credentials file {}", path.display()),
            Self::Token(_) => "token".to_owned(),
            Self::UserPassword { user, .. } => format!("user {user}"),
            Self::Anonymous => "no credentials".to_owned(),
        }
    }
}

/// A value to stand in for a credential in a test, made at run time.
///
/// Generated rather than written down, because no credential belongs in a
/// source file, not even an invented one: a literal that looks like a token
/// teaches a secret scanner and a reviewer to wave the real thing through.
/// The process id and the clock make it unlikely to occur in a message by
/// coincidence, so finding it there means it was echoed.
#[cfg(test)]
pub(crate) fn generated_secret() -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.subsec_nanos());
    format!("gen{}x{nanos}q", std::process::id())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Builds a lookup over a fixed list of name/value pairs.
    ///
    /// Returning `impl Fn` rather than mutating the process environment is
    /// the whole point of the injected lookup: `std::env::set_var` is
    /// `unsafe` in Rust 2024 and the harness runs tests in parallel threads.
    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> + use<> {
        let owned: Vec<(String, String)> = pairs
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        move |wanted: &str| {
            owned
                .iter()
                .find(|(name, _)| name == wanted)
                .map(|(_, value)| value.clone())
        }
    }

    /// Proves a token is invisible to the two traits that leak values by
    /// accident, and visible only through the one call that says so.
    ///
    /// `#[derive(Debug)]` on anything holding a credential is how a secret
    /// reaches a log without anybody deciding it should.
    #[test]
    fn a_secret_is_not_printed_by_debug_or_display() {
        let value = generated_secret();
        let secret = Secret::new(value.clone());
        assert_eq!(
            format!("{secret:?}"),
            "Secret([redacted])",
            "Debug must not print the value"
        );
        assert_eq!(
            format!("{secret}"),
            "[redacted]",
            "Display must not print the value"
        );
        // And the derived Debug of an enum holding one inherits that.
        let carried = NatsCredentials::Token(Secret::new(value.clone()));
        assert!(
            !format!("{carried:?}").contains(&value),
            "a derived Debug must not leak it either: {carried:?}"
        );
        assert_eq!(secret.expose(), value, "and it is still readable");
    }

    /// Proves the Google lookup honours the conventional variable and falls
    /// back to ambient credentials rather than failing.
    ///
    /// Failing without the variable would break the common production case,
    /// where a Google-managed instance supplies credentials through the
    /// metadata server and no variable is set at all.
    #[test]
    fn google_credentials_prefer_the_named_file_and_fall_back_to_ambient() {
        assert_eq!(
            GcsCredentials::from_env(env(&[(GOOGLE_APPLICATION_CREDENTIALS, "/keys/sa.json")])),
            GcsCredentials::ServiceAccountFile(PathBuf::from("/keys/sa.json")),
            "the conventional variable must be honoured"
        );
        assert_eq!(
            GcsCredentials::from_env(env(&[])),
            GcsCredentials::ApplicationDefault,
            "no variable means ambient credentials, not a failure"
        );
        assert_eq!(
            GcsCredentials::from_env(env(&[(GOOGLE_APPLICATION_CREDENTIALS, "   ")])),
            GcsCredentials::ApplicationDefault,
            "a blank variable is not a path"
        );
    }

    /// Proves the NATS precedence: a credentials file outranks a token, and a
    /// token outranks a user and password.
    ///
    /// Get this backwards and a `NATS_TOKEN` left in a shell by an unrelated
    /// tool sends the crawl to the server as the wrong identity, publishing
    /// into somebody else's account on a server permissive enough to accept
    /// it.
    #[test]
    fn nats_credentials_prefer_the_file_then_the_token() -> Result<()> {
        let token = generated_secret();
        let password = generated_secret();
        let all = [
            (NATS_CREDS, "/keys/crawler.creds"),
            (NATS_TOKEN, token.as_str()),
            (NATS_USER, "u"),
            (NATS_PASSWORD, password.as_str()),
        ];
        assert_eq!(
            NatsCredentials::from_env(env(&all))?,
            NatsCredentials::CredentialsFile(PathBuf::from("/keys/crawler.creds")),
            "the credentials file must win"
        );
        assert_eq!(
            NatsCredentials::from_env(env(&all[1..]))?,
            NatsCredentials::Token(Secret::new(token.clone())),
            "then the token"
        );
        assert_eq!(
            NatsCredentials::from_env(env(&all[2..]))?,
            NatsCredentials::UserPassword {
                user: "u".to_owned(),
                password: Secret::new(password.clone()),
            },
            "then user and password"
        );
        assert_eq!(
            NatsCredentials::from_env(env(&[]))?,
            NatsCredentials::Anonymous,
            "and nothing set is anonymous, which a local server accepts"
        );
        Ok(())
    }

    /// Proves half a user/password pair is refused, and that the message
    /// names the variable that is *missing* rather than the one that is set.
    ///
    /// Falling back to anonymous here is the silent failure: the crawl
    /// connects, publishes as nobody, and the password that was configured is
    /// never mentioned again.
    #[test]
    fn half_a_user_password_pair_is_refused_without_naming_the_value() {
        let Err(err) = NatsCredentials::from_env(env(&[(NATS_USER, "crawler")])) else {
            panic!("a user with no password must be refused, not silently anonymous");
        };
        let message = err.to_string();
        assert!(
            message.contains(NATS_PASSWORD),
            "the message must name the missing variable: {message}"
        );

        let password = generated_secret();
        let Err(err) = NatsCredentials::from_env(env(&[(NATS_PASSWORD, password.as_str())])) else {
            panic!("a password with no user must be refused");
        };
        let message = err.to_string();
        assert!(
            message.contains(NATS_USER),
            "the message must name the missing variable: {message}"
        );
        assert!(
            !message.contains(&password),
            "and must never echo the value it was given: {message}"
        );
    }

    /// Proves the phrase written to the log names the mechanism and never the
    /// secret, for every arm of both enums.
    ///
    /// Knowing *which* mechanism was used is most of the diagnosis when
    /// authentication fails; the value is never part of it.
    #[test]
    fn describe_names_the_mechanism_and_no_secret() {
        let token = generated_secret();
        let password = generated_secret();
        let described = [
            NatsCredentials::CredentialsFile(PathBuf::from("/keys/c.creds")).describe(),
            NatsCredentials::Token(Secret::new(token.clone())).describe(),
            NatsCredentials::UserPassword {
                user: "crawler".to_owned(),
                password: Secret::new(password.clone()),
            }
            .describe(),
            NatsCredentials::Anonymous.describe(),
            GcsCredentials::ServiceAccountFile(PathBuf::from("/keys/sa.json")).describe(),
            GcsCredentials::ApplicationDefault.describe(),
        ];
        for phrase in &described {
            assert!(
                !phrase.contains(&token) && !phrase.contains(&password),
                "a phrase meant for a log must carry no secret: {phrase}"
            );
            assert!(!phrase.is_empty(), "and must say something");
        }
        assert!(
            described[0].contains("/keys/c.creds"),
            "a path may be named"
        );
        assert!(described[2].contains("crawler"), "a user name may be named");
    }
}
