package io.github.kurosiko.yadori

import android.app.Application
import io.github.kurosiko.yadori.core.AppContainer

class YadoriApp : Application() {
    lateinit var container: AppContainer
        private set

    override fun onCreate() {
        super.onCreate()
        container = AppContainer(this)
        container.initializeAsync()
    }
}
