use zbus::{Connection, OwnedObjectPath, Proxy, Result};

use crate::iwd_interface::iwd_interface_impl;

iwd_interface_impl!(Adapter, "net.connman.iwd.Adapter");

impl Adapter {
    pub async fn name(&self) -> Result<String> {
        self.proxy.get_property("Name").await
    }

    pub async fn model(&self) -> Result<String> {
        self.proxy.get_property("Model").await
    }

    pub async fn vendor(&self) -> Result<String> {
        self.proxy.get_property("Vendor").await
    }

    pub async fn supported_modes(&self) -> Result<Vec<String>> {
        self.proxy.get_property("SupportedModes").await
    }

    pub async fn is_powered(&self) -> Result<bool> {
        let is_powered: bool = self.proxy.get_property("Powered").await?;
        Ok(is_powered)
    }

    pub async fn set_power(&self, mode: bool) -> Result<()> {
        self.proxy.set_property("Powered", mode).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use rstest::rstest;

    use super::*;
    use crate::{
        fake_iwd::{ADAPTER_PATH, FakeAdapter, FakeIwd, path},
        iwd_interface::IwdInterface,
    };

    async fn fake_with(adapter: FakeAdapter) -> (FakeIwd, Adapter) {
        let fake = FakeIwd::new().await;
        fake.serve(ADAPTER_PATH, adapter).await;
        let adapter = Adapter::new(fake.client.clone(), path(ADAPTER_PATH))
            .await
            .unwrap();
        (fake, adapter)
    }

    #[tokio::test]
    async fn properties() {
        let (_fake, adapter) = fake_with(FakeAdapter::default()).await;

        assert_eq!(adapter.name().await.unwrap(), "phy0");
        assert_eq!(adapter.model().await.unwrap(), "Wi-Fi 6 AX200");
        assert_eq!(adapter.vendor().await.unwrap(), "Intel Corporation");
        assert_eq!(adapter.supported_modes().await.unwrap(), ["station", "ap"]);
        assert!(adapter.is_powered().await.unwrap());
    }

    #[rstest]
    #[case(true)]
    #[case(false)]
    #[tokio::test]
    async fn set_power(#[case] powered: bool) {
        let (fake, adapter) = fake_with(FakeAdapter {
            powered: !powered,
            ..Default::default()
        })
        .await;

        adapter.set_power(powered).await.unwrap();

        let interface = fake.server.object_server();
        let interface = interface
            .interface::<_, FakeAdapter>(ADAPTER_PATH)
            .await
            .unwrap();
        assert_eq!(interface.get().await.powered, powered);
    }
}
