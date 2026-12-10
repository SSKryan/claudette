// Copied by `make android-init` into the generated project, next to the
// generated MainActivity (src-mobile/android/app/ mirrors gen/android/app/).
// Registered from Rust: src-mobile/src/android.rs.

package dev.claudette.mobile

import android.app.Activity
import android.os.Build
import app.tauri.PermissionState
import app.tauri.annotation.Command
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

private const val LOCAL_NETWORK = "localNetwork"

/** The first Android version that has ACCESS_LOCAL_NETWORK (Android 17). */
private const val ANDROID_17 = 37

/**
 * Asks for Android 17's local-network permission, which an app that targets
 * API 37 needs before it can open a connection to a computer on the same
 * Wi-Fi or Ethernet network, or look up a `.local` name. Without it such a
 * connection does not fail quickly: it times out.
 *
 * The app asks just before the first such connection (pairing with, or
 * reconnecting to, a computer on the local network), never at launch. The
 * permission is in the Nearby devices group, so that is the name Settings
 * shows it under.
 */
@TauriPlugin(
  permissions = [
    // The string, not Manifest.permission.ACCESS_LOCAL_NETWORK: the constant
    // only exists when compiling against API 37 or later.
    Permission(strings = ["android.permission.ACCESS_LOCAL_NETWORK"], alias = LOCAL_NETWORK)
  ]
)
class LocalNetworkPlugin(activity: Activity) : Plugin(activity) {
  /**
   * Resolves `{ granted }`. Before Android 17 the permission does not exist
   * and local-network access comes with INTERNET, so this is `true` without
   * asking. Otherwise it shows the system prompt unless the user has
   * already answered it; after two refusals Android stops showing the
   * prompt and this resolves `false` at once.
   */
  @Command
  fun ensure(invoke: Invoke) {
    if (Build.VERSION.SDK_INT < ANDROID_17 || getPermissionState(LOCAL_NETWORK) == PermissionState.GRANTED) {
      resolve(invoke, true)
    } else {
      requestPermissionForAlias(LOCAL_NETWORK, invoke, "ensureCallback")
    }
  }

  @PermissionCallback
  fun ensureCallback(invoke: Invoke) {
    resolve(invoke, getPermissionState(LOCAL_NETWORK) == PermissionState.GRANTED)
  }

  private fun resolve(invoke: Invoke, granted: Boolean) {
    val result = JSObject()
    result.put("granted", granted)
    invoke.resolve(result)
  }
}
