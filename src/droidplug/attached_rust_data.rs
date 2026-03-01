//! Utility for attaching some Rust data to a Java object.

use std::{
    any::Any,
    sync::{Arc, LazyLock, OnceLock, atomic::AtomicI64},
};

use dashmap::DashMap;
use jni::{
    Env, bind_java_type,
    objects::{JClass, JObject},
    refs::{Global, Reference},
    sys::jlong,
};

pub(super) fn load_java_classes(
    env: &Env,
    ctx: &jni::refs::LoaderContext,
) -> Result<(), jni::errors::Error> {
    CleanerAPI::get(env, ctx)?;
    RunnableAPI::get(env, ctx)?;
    CleanerRunnableAPI::get(env, ctx)?;
    Ok(())
}

bind_java_type! {
    Cleaner => "java.lang.ref.Cleaner",
    type_map = {
        Runnable => java.lang.Runnable,
    },
    methods {
        static fn create() -> Cleaner,
        fn register(obj: JObject, cb: Runnable) -> "java.lang.ref.Cleaner$Cleanable",
    }
}
bind_java_type! {
    Runnable => java.lang.Runnable,
    methods {
        fn run(),
    }
}
bind_java_type! {
    CleanerRunnable => "com.nonpolynomial.btleplug.android.impl2.CleanerRunnable",
    type_map = {
        Runnable => java.lang.Runnable,
    },
    is_instance_of {
        Runnable,
    },
    constructors {
        fn new(id: jlong),
    },
    native_methods {
        static fn clean(id: jlong),
    },
}
impl CleanerRunnableNativeInterface for CleanerRunnableAPI {
    type Error = jni::errors::Error;
    #[allow(private_interfaces)]
    fn clean<'local>(
        _env: &mut jni::Env<'local>,
        _cls: JClass<'local>,
        id: jni::sys::jlong,
    ) -> ::std::result::Result<(), Self::Error> {
        OBJ_MAP.remove(&id);
        Ok(())
    }
}

/// Global map of handles to their rust data. The cleaner will remove entries from this list
/// when the attached object is freed.
static OBJ_MAP: LazyLock<DashMap<jlong, Arc<dyn Any + Send + Sync>>> = LazyLock::new(DashMap::new);
/// Next handle to use for [`OBJ_MAP`]
static OBJ_MAP_ID: AtomicI64 = AtomicI64::new(0);
/// Java Cleaner instance
static CLEANER: OnceLock<Global<Cleaner<'static>>> = OnceLock::new();

/// Attaches Rust data to a Java object.
///
/// This is a safe alternative to [`Env::set_rust_field`] that will also drop the
/// data if the object becomes phantomly reachable.
///
/// `set_fn` should set the passed in `jlong` on an object (which `set_fn` may have just created),
/// then return that object. Once the return object is freed, the data will be dropped as well.
///
/// The data should _not_ contain any references to the object, even `Weak` ones, otherwise a
/// circular reference will be created and the object will never be freed.
///
/// Use [`get_rust_data`] to get a reference to the data, given the handle.
///
pub fn attach_rust_data<'local, T, E>(
    env: &mut Env<'local>,
    data: Arc<dyn Any + Send + Sync>,
    set_fn: impl FnOnce(&mut Env<'local>, jlong) -> std::result::Result<T, E>,
) -> std::result::Result<T, E>
where
    T: Reference + AsRef<JObject<'local>>,
    E: From<jni::errors::Error>,
{
    if CLEANER.get().is_none() {
        // mild race condition but the worst is that we create an empty cleaner that gets deallocated
        let cleaner = Cleaner::create(env)?;
        let cleaner = env.new_global_ref(cleaner)?;
        let _ = CLEANER.set(cleaner);
    }
    let cleaner = CLEANER.get().unwrap();
    let id = loop {
        let id = OBJ_MAP_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        match OBJ_MAP.entry(id) {
            dashmap::Entry::Occupied(_) => continue,
            dashmap::Entry::Vacant(e) => {
                e.insert(data);
                break id;
            }
        }
    };
    match set_fn(env, id) {
        Ok(v) => {
            let runner = Runnable::from(CleanerRunnable::new(env, id)?);

            // workaround for https://github.com/jni-rs/jni-rs/issues/773
            let v2 = env.new_local_ref(&v)?.into();

            cleaner.register(env, v2, runner)?;
            Ok(v)
        }
        Err(e) => Err(e),
    }
}

/// Gets rust data from a handle made by [`attach_rust_data`].
pub fn get_rust_data<T: Any + Send + Sync>(handle: i64) -> Option<Arc<T>> {
    OBJ_MAP
        .get(&handle)
        .map(|v| v.clone())
        .and_then(|v| Arc::downcast(v).ok())
}
