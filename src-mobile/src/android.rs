//! What only the Android build needs: the Keystore-backed secret store, the
//! hook that lets `rustls-platform-verifier` reach Android's certificate
//! verifier, and the plugin that asks for the local-network permission.
//!
//! Both go through JNI with the `JavaVM` and `Context` that Tauri's Android
//! shell registers with `ndk-context` before the Rust side starts. Neither
//! runs at launch: the store is opened when a command needs a secret, and
//! the verifier is set up when the relay's dependencies are first built
//! ([`crate::relay::native_deps`]).
//!
//! Nothing here can be unit-tested on a desktop host; `make android-smoke`
//! and the device checks in `src-mobile/README.md` ("Build for Android")
//! cover it.

use std::sync::Arc;

use claudette::device_identity::{IdentityError, KEYCHAIN_SERVICE, KeychainStore};
use tauri::Manager;

use crate::local_network::Access;

/// The named store this app keeps its secrets in: a SharedPreferences file
/// `keyring-claudette.xml`, each value encrypted with an AES-GCM key of the
/// same name that the Android Keystore generates and never exports. A name
/// of our own keeps it apart from any other library's default store.
const STORE_NAME: &str = "claudette";

/// The Android Keystore-backed store for the relay device identity, the
/// relay tokens and the paired servers' session tokens (D35 on #1111).
///
/// The key never leaves the Keystore, so the file is useless on another
/// phone; `android/AndroidManifest.overlay.xml` also keeps the file out of
/// backups and device transfers, so a restore never brings back values
/// without their key. The store needs no user authentication: like the iOS
/// items (`AfterFirstUnlockThisDeviceOnly`), a secret must be readable when
/// the app reconnects on its own.
///
/// Opening is idempotent and reads no credential. If the file holds
/// credentials but its key is gone, opening fails (never "no item"), so a
/// lost key cannot silently rotate the device identity.
pub fn keystore_store() -> Result<KeychainStore, IdentityError> {
    let config = std::collections::HashMap::from([("name", STORE_NAME)]);
    let store = android_native_keyring_store::Store::new_with_configuration(&config)
        .map_err(|e| IdentityError::KeychainUnavailable(e.to_string()))?;
    Ok(KeychainStore::with_credential_store(
        store as Arc<keyring_core::CredentialStore>,
        KEYCHAIN_SERVICE,
        // The store takes no entry modifiers.
        &[],
    ))
}

/// Give `rustls-platform-verifier` the JVM, the app's `Context` and its
/// class loader, which it needs before the first certificate check: on
/// Android the system trust store is only reachable through Java, by way of
/// the crate's Kotlin component (added to the Gradle build by
/// `android/app/claudette.gradle`).
///
/// The relay's HTTPS client and control socket are the only users (direct
/// pairing pins the server's certificate itself). Safe to call more than
/// once: the first call wins.
pub fn init_platform_verifier() -> Result<(), String> {
    let ctx = ndk_context::android_context();
    // SAFETY: `ndk-context` holds the process's `JavaVM` pointer, valid for
    // the life of the process.
    let vm = unsafe { jni::JavaVM::from_raw(ctx.vm().cast()) }
        .map_err(|e| format!("no Java VM for the certificate verifier: {e}"))?;
    let mut env = vm
        .attach_current_thread()
        .map_err(|e| format!("could not attach to the Java VM: {e}"))?;
    // SAFETY: `ndk-context` keeps a global reference to this `Context` for
    // the life of the process; the verifier takes its own global reference.
    let context = unsafe { jni::objects::JObject::from_raw(ctx.context().cast()) };
    rustls_platform_verifier::android::init_with_env(&mut env, context)
        .map_err(|e| format!("could not set up the certificate verifier: {e}"))
}

/// The Kotlin side of the local-network permission
/// (`android/app/src/main/java/.../LocalNetworkPlugin.kt`), held in app state.
pub struct LocalNetwork<R: tauri::Runtime>(tauri::plugin::PluginHandle<R>);

/// Registers `LocalNetworkPlugin`. The class lives in the app's own package,
/// which is the bundle identifier.
pub fn local_network_plugin<R: tauri::Runtime>() -> tauri::plugin::TauriPlugin<R> {
    tauri::plugin::Builder::new("local-network")
        .setup(|app, api| {
            let package = app.config().identifier.clone();
            let handle = api.register_android_plugin(&package, "LocalNetworkPlugin")?;
            app.manage(LocalNetwork(handle));
            Ok(())
        })
        .build()
}

#[derive(serde::Deserialize)]
struct EnsureResponse {
    granted: bool,
}

/// Ask Android for the local-network permission (see
/// [`crate::local_network`]). Before Android 17 the Kotlin side answers
/// "granted" without asking. A failed call is logged and reported as
/// [`Access::Unknown`], so the connection is still attempted.
pub async fn ensure_local_network(app: &tauri::AppHandle) -> Access {
    let Some(plugin) = app.try_state::<LocalNetwork<tauri::Wry>>() else {
        tracing::warn!(target: "claudette::mobile", "the local-network plugin is not registered");
        return Access::Unknown;
    };
    match plugin
        .0
        .run_mobile_plugin_async::<EnsureResponse>("ensure", ())
        .await
    {
        Ok(EnsureResponse { granted: true }) => Access::Granted,
        Ok(EnsureResponse { granted: false }) => Access::Denied,
        Err(e) => {
            tracing::warn!(target: "claudette::mobile", error = %e, "could not ask for the local-network permission");
            Access::Unknown
        }
    }
}
