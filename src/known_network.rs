use zbus::{Connection, OwnedObjectPath, OwnedVariant, Proxy, Result};

use crate::{iwd_interface::iwd_interface_impl, network::NetworkType};

iwd_interface_impl!(KnownNetwork, "net.connman.iwd.KnownNetwork");

impl KnownNetwork {
    pub async fn forget(&self) -> Result<()> {
        self.proxy.call_method("Forget", &()).await?;
        Ok(())
    }

    pub async fn name(&self) -> Result<String> {
        self.proxy.get_property("Name").await
    }

    pub async fn network_type(&self) -> Result<NetworkType> {
        self.proxy
            .get_property::<OwnedVariant>("Type")
            .await?
            .try_into()
    }

    pub async fn hidden(&self) -> Result<bool> {
        let hidden: bool = self.proxy.get_property("Hidden").await?;
        Ok(hidden)
    }

    pub async fn last_connected_time(&self) -> Result<String> {
        self.proxy.get_property("LastConnectedTime").await
    }

    pub async fn set_autoconnect(&self, auto_connect: bool) -> Result<()> {
        self.proxy.set_property("AutoConnect", auto_connect).await?;
        Ok(())
    }

    pub async fn get_autoconnect(&self) -> Result<bool> {
        let auto_connect: bool = self.proxy.get_property("AutoConnect").await?;
        Ok(auto_connect)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, atomic::Ordering};

    use rstest::rstest;

    use super::*;
    use crate::{
        fake_iwd::{FakeIwd, FakeKnownNetwork, KNOWN_NETWORK_PATH, path},
        iwd_interface::IwdInterface,
    };

    async fn fake_with(known_network: FakeKnownNetwork) -> (FakeIwd, KnownNetwork) {
        let fake = FakeIwd::new().await;
        fake.serve(KNOWN_NETWORK_PATH, known_network).await;
        let known_network = KnownNetwork::new(fake.client.clone(), path(KNOWN_NETWORK_PATH))
            .await
            .unwrap();
        (fake, known_network)
    }

    #[tokio::test]
    async fn properties() {
        let (_fake, known_network) = fake_with(FakeKnownNetwork {
            hidden: true,
            ..Default::default()
        })
        .await;

        assert_eq!(known_network.name().await.unwrap(), "iwdrs");
        assert_eq!(
            known_network.network_type().await.unwrap(),
            NetworkType::Psk
        );
        assert!(known_network.hidden().await.unwrap());
        assert_eq!(
            known_network.last_connected_time().await.unwrap(),
            "2026-12-30T10:00:00Z"
        );
        assert!(known_network.get_autoconnect().await.unwrap());
    }

    #[rstest]
    #[case(true)]
    #[case(false)]
    #[tokio::test]
    async fn set_autoconnect(#[case] auto_connect: bool) {
        let (fake, known_network) = fake_with(FakeKnownNetwork {
            auto_connect: !auto_connect,
            ..Default::default()
        })
        .await;

        known_network.set_autoconnect(auto_connect).await.unwrap();

        let interface = fake.server.object_server();
        let interface = interface
            .interface::<_, FakeKnownNetwork>(KNOWN_NETWORK_PATH)
            .await
            .unwrap();
        assert_eq!(interface.get().await.auto_connect, auto_connect);
    }

    #[tokio::test]
    async fn forget() {
        let forgotten = Arc::default();
        let (_fake, known_network) = fake_with(FakeKnownNetwork {
            forgotten: Arc::clone(&forgotten),
            ..Default::default()
        })
        .await;

        known_network.forget().await.unwrap();

        assert!(forgotten.load(Ordering::SeqCst));
    }
}
