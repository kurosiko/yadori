package io.github.kurosiko.yadori

import android.app.Activity
import android.os.Bundle
import android.widget.TextView
import uniffi.yadori_ffi.uniffiEnsureInitialized

class MainActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        uniffiEnsureInitialized()
        setContentView(TextView(this).apply { setText(R.string.bridge_ready) })
    }
}
