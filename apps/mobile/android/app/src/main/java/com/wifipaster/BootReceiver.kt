package com.wifipaster

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent

/** Stays on across reboots until switched off, like the computer version. */
class BootReceiver : BroadcastReceiver() {
  override fun onReceive(context: Context, intent: Intent) {
    if ((intent.action == Intent.ACTION_BOOT_COMPLETED ||
        intent.action == Intent.ACTION_MY_PACKAGE_REPLACED) &&
        Phone.prefs(context).getBoolean("on", false)) {
      SyncService.start(context)
    }
  }
}
