//! Android platform implementation

use std::fmt::{Display, Formatter};

use crate::api::BDAddr;

pub mod adapter;
pub mod manager;
pub mod peripheral;

mod android_bluetooth;
mod attached_rust_data;

/// Re-export of JNI used by BTLEPlug
pub use ::jni;

/// Loads Java classes used by BTLEPlug.
///
/// If you are getting `ClassNotFoundException`s, call this before using btleplug.
/// See [Google's JNI Tips][1].
///
/// Only the first call to this function will have an effect - the loaded classes will be cached.
/// [`init`] will call this using the class loader of the passed-in context.
///
/// [1]: https://developer.android.com/ndk/guides/jni-tips#faq:-why-didnt-findclass-find-my-class
pub fn load_java_classes(
    env: &jni::Env,
    ctx: &jni::refs::LoaderContext,
) -> std::result::Result<(), jni::errors::Error> {
    android_bluetooth::load_java_classes(env, ctx)?;
    attached_rust_data::load_java_classes(env, ctx)?;
    adapter::load_java_classes(env, ctx)?;
    peripheral::load_java_classes(env, ctx)?;
    Ok(())
}

/// Initializes BTLEPlug for Android - required before creating a manager.
///
/// `context` must be an Android context object - for example, your activity. BTLEPlug
/// will use the application context returned by `context.getApplicationContext`.
///
/// Only the first call to this function will have an effect.
///
/// This also calls [`load_java_classes`], using the provided context as a
/// loader context.
pub fn init(env: &mut jni::Env, context: &jni::objects::JObject) -> Result<(), jni::errors::Error> {
    load_java_classes(env, &jni::refs::LoaderContext::FromObject(context))?;
    manager::Manager::init(env, context)
}

#[cfg_attr(
    feature = "serde",
    derive(Serialize, Deserialize),
    serde(crate = "serde_cr")
)]
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PeripheralId(pub(super) BDAddr);
impl Display for PeripheralId {
    fn fmt(&self, f: &mut Formatter) -> std::fmt::Result {
        Display::fmt(&self.0, f)
    }
}

impl From<::jni::errors::Error> for crate::Error {
    fn from(err: ::jni::errors::Error) -> Self {
        Self::Other(Box::new(err))
    }
}
