package com.wifipaster

import org.json.JSONArray
import org.json.JSONObject

/** The Rust core. One function: a JSON request, a JSON answer. */
object Core {
  init {
    System.loadLibrary("wifipaster")
  }

  @JvmStatic private external fun call(request: String): String

  fun request(op: String, vararg args: Pair<String, Any?>): JSONObject {
    val request = JSONObject().put("op", op)
    for ((key, value) in args) {
      request.put(key, if (value is List<*>) JSONArray(value) else value)
    }
    val answer = JSONObject(call(request.toString()))
    if (answer.has("error")) throw RuntimeException(answer.getString("error"))
    return answer
  }
}
