use crate::{
    Result, api,
    droidplug::{adapter::Adapter, android_bluetooth::Context},
};
use async_trait::async_trait;
use jni::{Env, objects::JObject};
use once_cell::sync::OnceCell;

static APP_ADAPTER: OnceCell<Option<Adapter>> = OnceCell::new();

#[derive(Clone, Debug)]
pub struct Manager {
    adapter: Option<Adapter>,
}

impl Manager {
    pub(super) fn init(
        env: &mut Env,
        context: &JObject,
    ) -> std::result::Result<(), jni::errors::Error> {
        APP_ADAPTER
            .get_or_try_init(|| {
                let ctx = env.new_local_ref(context)?;
                let ctx = env.cast_local::<Context>(ctx)?;
                Adapter::get(env, ctx)
            })
            .map(|_| ())
    }

    /// Gets the global manager.
    ///
    /// Android: requires [`crate::platform::init`] to have been called.
    pub async fn new() -> crate::Result<Self> {
        Self::new_sync()
    }

    /// Android only: gets the global manager synchronously.
    ///
    /// Since all `Manager`s on Android are a handle to the same manager, getting
    /// it doesn't require asynchronous code, so this method is provided as a
    /// convenience.
    ///
    /// Requires [`crate::platform::init`] to have been called.
    pub fn new_sync() -> crate::Result<Self> {
        APP_ADAPTER
            .get()
            .cloned()
            .map(|adapter| Manager { adapter })
            .ok_or_else(|| {
                crate::Error::RuntimeError(
                    "Android BTLEPlug not initialized; call btleplug::platform::init".into(),
                )
            })
    }
}

#[async_trait]
impl api::Manager for Manager {
    type Adapter = Adapter;

    async fn adapters(&self) -> Result<Vec<Adapter>> {
        Ok(self.adapter.iter().cloned().collect())
    }
}
