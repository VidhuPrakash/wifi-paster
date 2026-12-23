package com.wifipaster

import com.facebook.react.BaseReactPackage
import com.facebook.react.bridge.NativeModule
import com.facebook.react.bridge.ReactApplicationContext
import com.facebook.react.module.model.ReactModuleInfo
import com.facebook.react.module.model.ReactModuleInfoProvider

class WifiPackage : BaseReactPackage() {
  private val name = NativeWifiPasterSpec.NAME

  override fun getModule(name: String, reactContext: ReactApplicationContext): NativeModule? =
      if (name == this.name) WifiModule(reactContext) else null

  override fun getReactModuleInfoProvider() = ReactModuleInfoProvider {
    mapOf(name to ReactModuleInfo(name, name, false, false, false, true))
  }
}
