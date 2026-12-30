//! A fake iwd service for tests.
//!
//! The fake objects are served on one end of a peer-to-peer D-Bus connection and the code under
//! test talks to them through the other end, so the tests need neither iwd nor a bus daemon.

use std::{
    collections::HashMap,
    os::unix::net::UnixStream,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use zbus::{
    Connection, Guid, OwnedObjectPath, OwnedVariant,
    connection::Builder,
    fdo, interface,
    object_server::{Interface, InterfaceRef},
};

use crate::{
    agent::{Agent, CancellationReason},
    error::agent::Canceled,
    iwd_interface::IwdInterface,
    network::Network,
    station::Station,
};

pub(crate) const IWD_PATH: &str = "/net/connman/iwd";
pub(crate) const ADAPTER_PATH: &str = "/net/connman/iwd/0";
pub(crate) const STATION_PATH: &str = "/net/connman/iwd/0/3";
pub(crate) const NETWORK_PATH: &str = "/net/connman/iwd/0/3/6977647273_psk";
pub(crate) const KNOWN_NETWORK_PATH: &str = "/net/connman/iwd/6977647273_psk";

pub(crate) fn path(path: &str) -> OwnedObjectPath {
    OwnedObjectPath::try_from(path).unwrap()
}

/// An error reply from iwd. The description has to match the `detailed_message` of the
/// corresponding iwdrs error variant.
#[derive(zbus::DBusError, Debug, Clone)]
#[zbus(prefix = "net.connman.iwd")]
pub(crate) enum IwdError {
    Aborted(String),
    AlreadyExists(String),
    Busy(String),
    Failed(String),
    InProgress(String),
    InvalidArguments(String),
    InvalidFormat(String),
    NoAgent(String),
    NotAvailable(String),
    NotConfigured(String),
    NotConnected(String),
    NotFound(String),
    NotSupported(String),
}

fn reply(error: &Option<IwdError>) -> Result<(), IwdError> {
    match error {
        Some(error) => Err(error.clone()),
        None => Ok(()),
    }
}

pub(crate) struct FakeIwd {
    pub server: Connection,
    pub client: Connection,
}

impl FakeIwd {
    pub async fn new() -> Self {
        let (server, client) = UnixStream::pair().unwrap();
        let (server, client) = futures_lite::future::zip(
            Builder::unix_stream(server)
                .server(Guid::generate())
                .p2p()
                .build(),
            Builder::unix_stream(client).p2p().build(),
        )
        .await;

        let fake = Self {
            server: server.unwrap(),
            client: client.unwrap(),
        };
        fake.serve("/", fdo::ObjectManager).await;
        fake
    }

    pub async fn serve<I: Interface>(&self, path: &str, interface: I) -> InterfaceRef<I> {
        let object_server = self.server.object_server();
        object_server.at(path, interface).await.unwrap();
        object_server.interface(path).await.unwrap()
    }

    pub async fn station(&self) -> Station {
        Station::new(self.client.clone(), path(STATION_PATH))
            .await
            .unwrap()
    }

    pub async fn network(&self) -> Network {
        Network::new(self.client.clone(), path(NETWORK_PATH))
            .await
            .unwrap()
    }
}

/// The path and levels of the registered signal level agent, if any.
pub(crate) type SignalLevelAgentRegistration = Arc<Mutex<Option<(OwnedObjectPath, Vec<i16>)>>>;

pub(crate) struct FakeStation {
    pub state: String,
    pub scanning: bool,
    pub connected_network: Option<OwnedObjectPath>,
    pub ordered_networks: Vec<(OwnedObjectPath, i16)>,
    pub hidden_access_points: Vec<(String, i16, String)>,
    pub error: Option<IwdError>,
    pub hidden_network_connects: Arc<Mutex<Vec<String>>>,
    pub signal_level_agent: SignalLevelAgentRegistration,
}

impl Default for FakeStation {
    fn default() -> Self {
        Self {
            state: "disconnected".to_string(),
            scanning: false,
            connected_network: None,
            ordered_networks: Vec::new(),
            hidden_access_points: Vec::new(),
            error: None,
            hidden_network_connects: Arc::default(),
            signal_level_agent: Arc::default(),
        }
    }
}

#[interface(name = "net.connman.iwd.Station")]
impl FakeStation {
    #[zbus(property)]
    fn state(&self) -> String {
        self.state.clone()
    }

    #[zbus(property)]
    fn scanning(&self) -> bool {
        self.scanning
    }

    #[zbus(property)]
    fn connected_network(&self) -> fdo::Result<OwnedObjectPath> {
        self.connected_network
            .clone()
            .ok_or_else(|| fdo::Error::UnknownProperty("ConnectedNetwork".to_string()))
    }

    fn scan(&self) -> Result<(), IwdError> {
        reply(&self.error)
    }

    fn disconnect(&self) -> Result<(), IwdError> {
        reply(&self.error)
    }

    fn get_ordered_networks(&self) -> Vec<(OwnedObjectPath, i16)> {
        self.ordered_networks.clone()
    }

    fn get_hidden_access_points(&self) -> Vec<(String, i16, String)> {
        self.hidden_access_points.clone()
    }

    fn connect_hidden_network(&self, ssid: String) -> Result<(), IwdError> {
        self.hidden_network_connects.lock().unwrap().push(ssid);
        reply(&self.error)
    }

    fn register_signal_level_agent(&self, agent: OwnedObjectPath, levels: Vec<i16>) {
        *self.signal_level_agent.lock().unwrap() = Some((agent, levels));
    }

    fn unregister_signal_level_agent(&self, agent: OwnedObjectPath) -> fdo::Result<()> {
        let mut registered = self.signal_level_agent.lock().unwrap();
        match registered.as_ref() {
            Some((path, _)) if *path == agent => {
                *registered = None;
                Ok(())
            }
            _ => Err(fdo::Error::InvalidArgs("agent not registered".to_string())),
        }
    }
}

#[derive(Default)]
pub(crate) struct FakeStationDiagnostics {
    pub diagnostics: HashMap<String, OwnedVariant>,
    pub error: Option<IwdError>,
}

#[interface(name = "net.connman.iwd.StationDiagnostic")]
impl FakeStationDiagnostics {
    fn get_diagnostics(&self) -> Result<HashMap<String, OwnedVariant>, IwdError> {
        reply(&self.error)?;
        Ok(self.diagnostics.clone())
    }
}

pub(crate) struct FakeNetwork {
    pub name: String,
    pub network_type: String,
    pub connected: bool,
    pub device: OwnedObjectPath,
    pub known_network: Option<OwnedObjectPath>,
    pub error: Option<IwdError>,
}

impl Default for FakeNetwork {
    fn default() -> Self {
        Self {
            name: "iwdrs".to_string(),
            network_type: "psk".to_string(),
            connected: false,
            device: path(STATION_PATH),
            known_network: None,
            error: None,
        }
    }
}

#[interface(name = "net.connman.iwd.Network")]
impl FakeNetwork {
    #[zbus(property)]
    fn name(&self) -> String {
        self.name.clone()
    }

    #[zbus(property, name = "Type")]
    fn network_type(&self) -> String {
        self.network_type.clone()
    }

    #[zbus(property)]
    fn connected(&self) -> bool {
        self.connected
    }

    #[zbus(property)]
    fn device(&self) -> OwnedObjectPath {
        self.device.clone()
    }

    #[zbus(property)]
    fn known_network(&self) -> fdo::Result<OwnedObjectPath> {
        self.known_network
            .clone()
            .ok_or_else(|| fdo::Error::UnknownProperty("KnownNetwork".to_string()))
    }

    fn connect(&self) -> Result<(), IwdError> {
        reply(&self.error)
    }
}

pub(crate) struct FakeDevice {
    pub name: String,
    pub address: String,
    pub adapter: OwnedObjectPath,
    pub mode: String,
    pub powered: bool,
}

impl Default for FakeDevice {
    fn default() -> Self {
        Self {
            name: "wlan0".to_string(),
            address: "aa:bb:cc:dd:ee:ff".to_string(),
            adapter: path(ADAPTER_PATH),
            mode: "station".to_string(),
            powered: true,
        }
    }
}

#[interface(name = "net.connman.iwd.Device")]
impl FakeDevice {
    #[zbus(property)]
    fn name(&self) -> String {
        self.name.clone()
    }

    #[zbus(property)]
    fn address(&self) -> String {
        self.address.clone()
    }

    #[zbus(property)]
    fn adapter(&self) -> OwnedObjectPath {
        self.adapter.clone()
    }

    #[zbus(property)]
    fn mode(&self) -> String {
        self.mode.clone()
    }

    #[zbus(property)]
    fn set_mode(&mut self, mode: String) {
        self.mode = mode;
    }

    #[zbus(property)]
    fn powered(&self) -> bool {
        self.powered
    }

    #[zbus(property)]
    fn set_powered(&mut self, powered: bool) {
        self.powered = powered;
    }
}

pub(crate) struct FakeAdapter {
    pub name: String,
    pub model: String,
    pub vendor: String,
    pub supported_modes: Vec<String>,
    pub powered: bool,
}

impl Default for FakeAdapter {
    fn default() -> Self {
        Self {
            name: "phy0".to_string(),
            model: "Wi-Fi 6 AX200".to_string(),
            vendor: "Intel Corporation".to_string(),
            supported_modes: vec!["station".to_string(), "ap".to_string()],
            powered: true,
        }
    }
}

#[interface(name = "net.connman.iwd.Adapter")]
impl FakeAdapter {
    #[zbus(property)]
    fn name(&self) -> String {
        self.name.clone()
    }

    #[zbus(property)]
    fn model(&self) -> String {
        self.model.clone()
    }

    #[zbus(property)]
    fn vendor(&self) -> String {
        self.vendor.clone()
    }

    #[zbus(property)]
    fn supported_modes(&self) -> Vec<String> {
        self.supported_modes.clone()
    }

    #[zbus(property)]
    fn powered(&self) -> bool {
        self.powered
    }

    #[zbus(property)]
    fn set_powered(&mut self, powered: bool) {
        self.powered = powered;
    }
}

pub(crate) struct FakeKnownNetwork {
    pub name: String,
    pub network_type: String,
    pub hidden: bool,
    pub last_connected_time: String,
    pub auto_connect: bool,
    pub forgotten: Arc<AtomicBool>,
}

impl Default for FakeKnownNetwork {
    fn default() -> Self {
        Self {
            name: "iwdrs".to_string(),
            network_type: "psk".to_string(),
            hidden: false,
            last_connected_time: "2026-12-30T10:00:00Z".to_string(),
            auto_connect: true,
            forgotten: Arc::default(),
        }
    }
}

#[interface(name = "net.connman.iwd.KnownNetwork")]
impl FakeKnownNetwork {
    #[zbus(property)]
    fn name(&self) -> String {
        self.name.clone()
    }

    #[zbus(property, name = "Type")]
    fn network_type(&self) -> String {
        self.network_type.clone()
    }

    #[zbus(property)]
    fn hidden(&self) -> bool {
        self.hidden
    }

    #[zbus(property)]
    fn last_connected_time(&self) -> String {
        self.last_connected_time.clone()
    }

    #[zbus(property)]
    fn auto_connect(&self) -> bool {
        self.auto_connect
    }

    #[zbus(property)]
    fn set_auto_connect(&mut self, auto_connect: bool) {
        self.auto_connect = auto_connect;
    }

    fn forget(&self) {
        self.forgotten.store(true, Ordering::SeqCst);
    }
}

#[derive(Default)]
pub(crate) struct FakeAccessPoint {
    pub started: bool,
    pub scanning: bool,
    pub frequency: Option<u32>,
    pub name: Option<String>,
    pub pairwise_ciphers: Option<Vec<String>>,
    pub group_cipher: Option<String>,
    pub ordered_networks: Vec<HashMap<String, OwnedVariant>>,
    pub error: Option<IwdError>,
    pub calls: Arc<Mutex<Vec<String>>>,
}

impl FakeAccessPoint {
    fn record(&self, call: String) -> Result<(), IwdError> {
        self.calls.lock().unwrap().push(call);
        reply(&self.error)
    }
}

fn missing(property: &str) -> fdo::Error {
    fdo::Error::UnknownProperty(property.to_string())
}

#[interface(name = "net.connman.iwd.AccessPoint")]
impl FakeAccessPoint {
    #[zbus(property)]
    fn started(&self) -> bool {
        self.started
    }

    #[zbus(property)]
    fn scanning(&self) -> bool {
        self.scanning
    }

    #[zbus(property)]
    fn frequency(&self) -> fdo::Result<u32> {
        self.frequency.ok_or_else(|| missing("Frequency"))
    }

    #[zbus(property)]
    fn name(&self) -> fdo::Result<String> {
        self.name.clone().ok_or_else(|| missing("Name"))
    }

    #[zbus(property)]
    fn pairwise_ciphers(&self) -> fdo::Result<Vec<String>> {
        self.pairwise_ciphers
            .clone()
            .ok_or_else(|| missing("PairwiseCiphers"))
    }

    #[zbus(property)]
    fn group_cipher(&self) -> fdo::Result<String> {
        self.group_cipher
            .clone()
            .ok_or_else(|| missing("GroupCipher"))
    }

    fn start(&self, ssid: String, psk: String) -> Result<(), IwdError> {
        self.record(format!("Start({ssid}, {psk})"))
    }

    fn stop(&self) -> Result<(), IwdError> {
        self.record("Stop".to_string())
    }

    fn start_profile(&self, ssid: String) -> Result<(), IwdError> {
        self.record(format!("StartProfile({ssid})"))
    }

    fn scan(&self) -> Result<(), IwdError> {
        self.record("Scan".to_string())
    }

    fn get_ordered_networks(&self) -> Vec<HashMap<String, OwnedVariant>> {
        self.ordered_networks.clone()
    }
}

#[derive(Default)]
pub(crate) struct FakeAccessPointDiagnostics {
    pub diagnostics: Vec<HashMap<String, OwnedVariant>>,
}

#[interface(name = "net.connman.iwd.AccessPointDiagnostic")]
impl FakeAccessPointDiagnostics {
    fn get_diagnostics(&self) -> Vec<HashMap<String, OwnedVariant>> {
        self.diagnostics.clone()
    }
}

pub(crate) struct FakeDaemon {
    pub info: HashMap<String, OwnedVariant>,
}

#[interface(name = "net.connman.iwd.Daemon")]
impl FakeDaemon {
    fn get_info(&self) -> HashMap<String, OwnedVariant> {
        self.info.clone()
    }
}

#[derive(Default)]
pub(crate) struct FakeAgentManager {
    pub agents: Arc<Mutex<Vec<OwnedObjectPath>>>,
}

#[interface(name = "net.connman.iwd.AgentManager")]
impl FakeAgentManager {
    fn register_agent(&self, agent: OwnedObjectPath) {
        self.agents.lock().unwrap().push(agent);
    }
}

/// An [`Agent`] that records every call and answers with values derived from the network name,
/// or cancels every request.
#[derive(Clone, Default)]
pub(crate) struct TestAgent {
    pub cancel: bool,
    pub calls: Arc<Mutex<Vec<String>>>,
}

impl TestAgent {
    async fn answer(&self, call: &str, network: &Network) -> Result<String, Canceled> {
        let name = network.name().await.unwrap();
        self.calls.lock().unwrap().push(format!("{call}({name})"));
        if self.cancel {
            return Err(Canceled());
        }
        Ok(format!("{call}-for-{name}"))
    }
}

impl Agent for TestAgent {
    fn release(&self) {
        self.calls.lock().unwrap().push("Release".to_string());
    }

    async fn request_passphrase(&self, network: &Network) -> Result<String, Canceled> {
        self.answer("passphrase", network).await
    }

    async fn request_private_key_passphrase(&self, network: &Network) -> Result<String, Canceled> {
        self.answer("private-key-passphrase", network).await
    }

    async fn request_user_name_and_passphrase(
        &self,
        network: &Network,
    ) -> Result<(String, String), Canceled> {
        let passphrase = self.answer("user-name-and-passphrase", network).await?;
        Ok(("user".to_string(), passphrase))
    }

    async fn request_user_password(
        &self,
        network: &Network,
        user_name: Option<&String>,
    ) -> Result<String, Canceled> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("user-name({user_name:?})"));
        self.answer("user-password", network).await
    }

    fn cancel(&self, reason: CancellationReason) {
        self.calls
            .lock()
            .unwrap()
            .push(format!("Cancel({reason:?})"));
    }
}
