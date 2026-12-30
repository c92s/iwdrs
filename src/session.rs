use crate::{
    access_point::{AccessPoint, AccessPointDiagnostics},
    adapter::Adapter,
    agent::{Agent, AgentManager},
    daemon::Daemon,
    device::Device,
    iwd_interface::{self, IwdInterface},
    known_network::KnownNetwork,
    station::{Station, StationDiagnostics},
};
use std::collections::HashMap;
use uuid::Uuid;
use zbus::{
    Connection, OwnedObjectPath, OwnedVariant, fdo::ObjectManagerProxy, names::OwnedInterfaceName,
    proxy::CacheProperties,
};

type OwnedPropertiesMap = HashMap<String, OwnedVariant>;
type OwnedInterfaceMap = HashMap<OwnedInterfaceName, OwnedPropertiesMap>;

#[derive(Debug)]
pub struct Session {
    connection: Connection,
    object_manager: ObjectManagerProxy<'static>,
}

impl Session {
    pub async fn new() -> zbus::Result<Self> {
        Self::with_connection(Connection::system().await?).await
    }

    async fn with_connection(connection: Connection) -> zbus::Result<Self> {
        let object_manager = ObjectManagerProxy::builder(&connection)
            .destination("net.connman.iwd")
            .path("/")
            .cache_properties(CacheProperties::No)
            .build()
            .await?;

        Ok(Self {
            connection,
            object_manager,
        })
    }

    async fn managed_objects(&self) -> zbus::Result<HashMap<OwnedObjectPath, OwnedInterfaceMap>> {
        Ok(self.object_manager.get_managed_objects().await?)
    }

    async fn collect_interface<Output: iwd_interface::IwdInterface>(
        &self,
    ) -> zbus::Result<Vec<Output>> {
        let objects = self.managed_objects().await?;

        let paths = objects
            .into_iter()
            .filter(|(_, interfaces)| {
                interfaces
                    .keys()
                    .any(|interface| interface.as_str() == Output::INTERFACE)
            })
            .map(|(path, _)| path);

        let mut results = Vec::new();
        for path in paths {
            results.push(Output::new(self.connection.clone(), path).await?);
        }
        Ok(results)
    }

    pub async fn adapters(&self) -> zbus::Result<Vec<Adapter>> {
        self.collect_interface().await
    }

    pub async fn daemon(&self) -> zbus::Result<Daemon> {
        let path = OwnedObjectPath::try_from("/net/connman/iwd")?;
        Daemon::new(self.connection.clone(), path).await
    }

    pub async fn devices(&self) -> zbus::Result<Vec<Device>> {
        self.collect_interface().await
    }

    pub async fn stations(&self) -> zbus::Result<Vec<Station>> {
        self.collect_interface().await
    }

    pub async fn stations_diagnostics(&self) -> zbus::Result<Vec<StationDiagnostics>> {
        self.collect_interface().await
    }

    pub async fn access_points(&self) -> zbus::Result<Vec<AccessPoint>> {
        self.collect_interface().await
    }

    pub async fn access_points_diagnostics(&self) -> zbus::Result<Vec<AccessPointDiagnostics>> {
        self.collect_interface().await
    }

    pub async fn register_agent(&self, agent: impl Agent) -> zbus::Result<AgentManager> {
        let path =
            OwnedObjectPath::try_from(format!("/iwdrs/agent/{}", Uuid::new_v4().as_simple()))?;
        let agent_manager = AgentManager::new(self.connection.clone(), path);
        agent_manager.register_agent(agent).await?;

        Ok(agent_manager)
    }

    pub async fn known_networks(&self) -> zbus::Result<Vec<KnownNetwork>> {
        self.collect_interface().await
    }
}

#[cfg(test)]
mod tests {
    use zbus::{OwnedVariant, Variant};

    use super::*;
    use crate::fake_iwd::{
        ADAPTER_PATH, FakeAccessPoint, FakeAccessPointDiagnostics, FakeAdapter, FakeAgentManager,
        FakeDaemon, FakeDevice, FakeIwd, FakeKnownNetwork, FakeNetwork, FakeStation,
        FakeStationDiagnostics, IWD_PATH, KNOWN_NETWORK_PATH, NETWORK_PATH, STATION_PATH,
        TestAgent,
    };

    const ACCESS_POINT_PATH: &str = "/net/connman/iwd/0/4";

    fn variant<'a>(value: impl Into<Variant<'a>>) -> OwnedVariant {
        value.into().try_into().unwrap()
    }

    async fn session(fake: &FakeIwd) -> Session {
        Session::with_connection(fake.client.clone()).await.unwrap()
    }

    #[tokio::test]
    async fn collects_objects_by_interface() {
        let fake = FakeIwd::new().await;
        fake.serve(ADAPTER_PATH, FakeAdapter::default()).await;
        fake.serve(STATION_PATH, FakeDevice::default()).await;
        fake.serve(STATION_PATH, FakeStation::default()).await;
        fake.serve(STATION_PATH, FakeStationDiagnostics::default())
            .await;
        fake.serve(ACCESS_POINT_PATH, FakeAccessPoint::default())
            .await;
        fake.serve(ACCESS_POINT_PATH, FakeAccessPointDiagnostics::default())
            .await;
        fake.serve(NETWORK_PATH, FakeNetwork::default()).await;
        fake.serve(KNOWN_NETWORK_PATH, FakeKnownNetwork::default())
            .await;
        let session = session(&fake).await;

        let adapters = session.adapters().await.unwrap();
        let devices = session.devices().await.unwrap();
        let stations = session.stations().await.unwrap();
        let known_networks = session.known_networks().await.unwrap();

        assert_eq!(adapters.len(), 1);
        assert_eq!(adapters[0].name().await.unwrap(), "phy0");
        assert_eq!(devices.len(), 1);
        assert_eq!(devices[0].name().await.unwrap(), "wlan0");
        assert_eq!(stations.len(), 1);
        assert_eq!(
            stations[0].state().await.unwrap(),
            crate::station::State::Disconnected
        );
        assert_eq!(session.stations_diagnostics().await.unwrap().len(), 1);
        assert_eq!(session.access_points().await.unwrap().len(), 1);
        assert_eq!(session.access_points_diagnostics().await.unwrap().len(), 1);
        assert_eq!(known_networks.len(), 1);
        assert_eq!(known_networks[0].name().await.unwrap(), "iwdrs");
    }

    #[tokio::test]
    async fn collects_nothing_without_objects() {
        let fake = FakeIwd::new().await;
        let session = session(&fake).await;

        assert!(session.adapters().await.unwrap().is_empty());
        assert!(session.devices().await.unwrap().is_empty());
        assert!(session.stations().await.unwrap().is_empty());
        assert!(session.stations_diagnostics().await.unwrap().is_empty());
        assert!(session.access_points().await.unwrap().is_empty());
        assert!(
            session
                .access_points_diagnostics()
                .await
                .unwrap()
                .is_empty()
        );
        assert!(session.known_networks().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn daemon() {
        let fake = FakeIwd::new().await;
        fake.serve(
            IWD_PATH,
            FakeDaemon {
                info: HashMap::from([
                    ("StateDirectory".to_string(), variant("/var/lib/iwd")),
                    ("Version".to_string(), variant("3.10")),
                    ("NetworkConfigurationEnabled".to_string(), variant(false)),
                ]),
            },
        )
        .await;
        let session = session(&fake).await;

        let info = session.daemon().await.unwrap().get_info().await.unwrap();

        assert_eq!(info.version, "3.10");
        assert!(!info.network_config_enabled);
    }

    #[tokio::test]
    async fn register_agent() {
        let fake = FakeIwd::new().await;
        let agent_manager = fake.serve(IWD_PATH, FakeAgentManager::default()).await;
        let session = session(&fake).await;

        let agent = session.register_agent(TestAgent::default()).await.unwrap();

        let agents = agent_manager.get().await.agents.lock().unwrap().clone();
        assert_eq!(agents, [agent.dbus_path]);
        assert!(agents[0].as_str().starts_with("/iwdrs/agent/"));
    }
}
