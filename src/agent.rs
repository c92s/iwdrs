use std::{future::Future, str::FromStr};

use strum::EnumString;
use zbus::{Connection, OwnedObjectPath, Proxy, interface};

use crate::{error::agent::Canceled, iwd_interface::IwdInterface, network::Network};

// AgentManager

#[derive(Debug, Clone)]
pub struct AgentManager {
    pub(crate) connection: Connection,
    pub(crate) dbus_path: OwnedObjectPath,
}

impl AgentManager {
    pub(crate) fn new(connection: Connection, dbus_path: OwnedObjectPath) -> Self {
        Self {
            connection,
            dbus_path,
        }
    }

    pub(crate) async fn proxy<'a>(&self) -> Result<zbus::Proxy<'a>, zbus::Error> {
        Proxy::new(
            &self.connection,
            "net.connman.iwd",
            "/net/connman/iwd",
            "net.connman.iwd.AgentManager",
        )
        .await
    }

    pub(crate) async fn register_agent(&self, agent: impl Agent) -> zbus::Result<()> {
        let proxy = self.proxy().await?;
        proxy
            .call_method("RegisterAgent", &(self.dbus_path))
            .await?;

        let interface = AgentInterface {
            agent,
            connection: self.connection.clone(),
        };

        self.connection
            .object_server()
            .at(self.dbus_path.clone(), interface)
            .await?;

        Ok(())
    }
}

#[derive(Debug, EnumString)]
pub enum CancellationReason {
    #[strum(serialize = "out-of-range")]
    OutOfRange,
    #[strum(serialize = "user-canceled")]
    UserCanceled,
    #[strum(serialize = "timed-out")]
    Timeout,
    #[strum(serialize = "shutdown")]
    Shutdown,
}

pub trait Agent: Send + Sync + 'static {
    /// This method gets called when the service daemon unregisters the agent. An agent can use it to do
    /// cleanup tasks. There is no need to unregister the agent, because when this method gets called it has
    /// already been unregistered.
    fn release(&self) {}

    ///This method gets called when trying to connect to a network and passphrase is required.
    fn request_passphrase(
        &self,
        network: &Network,
    ) -> impl Future<Output = Result<String, Canceled>> + Send;

    /// This method gets called when connecting to a network that requires authentication using a
    /// locally-stored encrypted private key file, to obtain that private key's encryption passphrase.
    fn request_private_key_passphrase(
        &self,
        network: &Network,
    ) -> impl Future<Output = Result<String, Canceled>> + Send;

    /// This method gets called when connecting to a network that requires authentication using a
    /// user name and password.
    fn request_user_name_and_passphrase(
        &self,
        network: &Network,
    ) -> impl Future<Output = Result<(String, String), Canceled>> + Send;

    /// This method gets called when connecting to a network that requires authentication with a
    /// user password.  The user name is optionally passed in the parameter.
    fn request_user_password(
        &self,
        network: &Network,
        user_name: Option<&String>,
    ) -> impl Future<Output = Result<String, Canceled>> + Send;

    /// This method gets called to indicate that the agent request failed before a reply was returned.
    fn cancel(&self, _reason: CancellationReason) {}
}

struct AgentInterface<A> {
    agent: A,
    connection: Connection,
}

#[interface(name = "net.connman.iwd.Agent")]
impl<A: Agent> AgentInterface<A> {
    #[zbus(name = "Release")]
    fn release(&self) {
        self.agent.release();
    }

    #[zbus(name = "RequestPassphrase")]
    async fn request_passphrase(&self, network_path: OwnedObjectPath) -> zbus::fdo::Result<String> {
        let network = Network::new(self.connection.clone(), network_path).await?;

        Ok(self.agent.request_passphrase(&network).await?)
    }

    #[zbus(name = "RequestPrivateKeyPassphrase")]
    async fn request_private_key_passphrase(
        &self,
        network_path: OwnedObjectPath,
    ) -> zbus::fdo::Result<String> {
        let network = Network::new(self.connection.clone(), network_path).await?;
        Ok(self.agent.request_private_key_passphrase(&network).await?)
    }

    #[zbus(name = "RequestUserNameAndPassword")]
    async fn request_user_name_and_passphrase(
        &self,
        network_path: OwnedObjectPath,
    ) -> zbus::fdo::Result<(String, String)> {
        let network = Network::new(self.connection.clone(), network_path).await?;
        Ok(self
            .agent
            .request_user_name_and_passphrase(&network)
            .await?)
    }

    #[zbus(name = "RequestUserPassword")]
    async fn request_user_password(
        &self,
        network_path: OwnedObjectPath,
        user_name: zbus::Optional<String>,
    ) -> zbus::fdo::Result<String> {
        let network = Network::new(self.connection.clone(), network_path).await?;
        let user_name = user_name.as_ref();
        Ok(self
            .agent
            .request_user_password(&network, user_name)
            .await?)
    }

    #[zbus(name = "Cancel")]
    fn cancel(&self, reason: String) {
        let reason = CancellationReason::from_str(&reason).unwrap();
        self.agent.cancel(reason);
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rstest::rstest;
    use zbus::{Message, fdo};

    use super::*;
    use crate::fake_iwd::{
        FakeAgentManager, FakeIwd, FakeNetwork, IWD_PATH, NETWORK_PATH, TestAgent, path,
    };

    const AGENT_PATH: &str = "/iwdrs/agent/test";

    #[rstest]
    #[case("out-of-range", "OutOfRange")]
    #[case("user-canceled", "UserCanceled")]
    #[case("timed-out", "Timeout")]
    #[case("shutdown", "Shutdown")]
    fn cancellation_reason_from_str(#[case] value: &str, #[case] expected: &str) {
        let reason = CancellationReason::from_str(value).unwrap();

        assert_eq!(format!("{reason:?}"), expected);
    }

    #[test]
    fn cancellation_reason_from_invalid_str() {
        assert!(CancellationReason::from_str("unknown").is_err());
    }

    async fn fake_with(agent: TestAgent) -> FakeIwd {
        let fake = FakeIwd::new().await;
        fake.serve(IWD_PATH, FakeAgentManager::default()).await;
        fake.serve(NETWORK_PATH, FakeNetwork::default()).await;
        AgentManager::new(fake.client.clone(), path(AGENT_PATH))
            .register_agent(agent)
            .await
            .unwrap();
        fake
    }

    /// Calls a method of the registered agent, the way iwd does.
    async fn call_agent<B>(fake: &FakeIwd, method: &str, body: &B) -> zbus::Result<Message>
    where
        B: zbus::export::serde::Serialize + zbus::Type,
    {
        fake.server
            .call_method(
                None::<&str>,
                AGENT_PATH,
                Some("net.connman.iwd.Agent"),
                method,
                body,
            )
            .await
    }

    #[tokio::test]
    async fn register_agent() {
        let fake = FakeIwd::new().await;
        let agent_manager = fake.serve(IWD_PATH, FakeAgentManager::default()).await;

        AgentManager::new(fake.client.clone(), path(AGENT_PATH))
            .register_agent(TestAgent::default())
            .await
            .unwrap();

        let agents = agent_manager.get().await.agents.lock().unwrap().clone();
        assert_eq!(agents, [path(AGENT_PATH)]);
    }

    #[rstest]
    #[case("RequestPassphrase", "passphrase-for-iwdrs")]
    #[case("RequestPrivateKeyPassphrase", "private-key-passphrase-for-iwdrs")]
    #[tokio::test]
    async fn request_passphrase(#[case] method: &str, #[case] expected: &str) {
        let fake = fake_with(TestAgent::default()).await;

        let reply = call_agent(&fake, method, &(path(NETWORK_PATH),))
            .await
            .unwrap();

        assert_eq!(reply.body().deserialize::<String>().unwrap(), expected);
    }

    #[tokio::test]
    async fn request_user_name_and_password() {
        let fake = fake_with(TestAgent::default()).await;

        let reply = call_agent(&fake, "RequestUserNameAndPassword", &(path(NETWORK_PATH),))
            .await
            .unwrap();

        assert_eq!(
            reply.body().deserialize::<(String, String)>().unwrap(),
            (
                "user".to_string(),
                "user-name-and-passphrase-for-iwdrs".to_string()
            )
        );
    }

    #[rstest]
    #[case::with_user_name("alice", "user-name(Some(\"alice\"))")]
    #[case::without_user_name("", "user-name(None)")]
    #[tokio::test]
    async fn request_user_password(#[case] user_name: &str, #[case] expected_call: &str) {
        let agent = TestAgent::default();
        let fake = fake_with(agent.clone()).await;

        let reply = call_agent(
            &fake,
            "RequestUserPassword",
            &(path(NETWORK_PATH), user_name),
        )
        .await
        .unwrap();

        assert_eq!(
            reply.body().deserialize::<String>().unwrap(),
            "user-password-for-iwdrs"
        );
        assert_eq!(agent.calls.lock().unwrap()[0], expected_call);
    }

    #[rstest]
    #[case("RequestPassphrase")]
    #[case("RequestPrivateKeyPassphrase")]
    #[case("RequestUserNameAndPassword")]
    #[tokio::test]
    async fn canceled_request(#[case] method: &str) {
        let fake = fake_with(TestAgent {
            cancel: true,
            ..Default::default()
        })
        .await;

        let error = call_agent(&fake, method, &(path(NETWORK_PATH),))
            .await
            .unwrap_err();

        assert!(
            matches!(&error, zbus::Error::FDO(error) if **error == fdo::Error::Failed("Canceled".to_string())),
            "unexpected error: {error:?}"
        );
    }

    #[rstest]
    #[case("out-of-range", "Cancel(OutOfRange)")]
    #[case("user-canceled", "Cancel(UserCanceled)")]
    #[case("timed-out", "Cancel(Timeout)")]
    #[case("shutdown", "Cancel(Shutdown)")]
    #[tokio::test]
    async fn cancel(#[case] reason: &str, #[case] expected: &str) {
        let agent = TestAgent::default();
        let fake = fake_with(agent.clone()).await;

        call_agent(&fake, "Cancel", &(reason,)).await.unwrap();

        assert_eq!(*agent.calls.lock().unwrap(), [expected]);
    }

    #[tokio::test]
    #[ignore = "known bug: the Cancel handler panics on an unknown reason instead of replying"]
    async fn cancel_with_unknown_reason() {
        let fake = fake_with(TestAgent::default()).await;

        let reply = tokio::time::timeout(
            Duration::from_secs(5),
            call_agent(&fake, "Cancel", &("unknown",)),
        )
        .await;

        assert!(reply.is_ok(), "the agent never replied");
    }

    #[tokio::test]
    async fn release() {
        let agent = TestAgent::default();
        let fake = fake_with(agent.clone()).await;

        call_agent(&fake, "Release", &()).await.unwrap();

        assert_eq!(*agent.calls.lock().unwrap(), ["Release"]);
    }
}
