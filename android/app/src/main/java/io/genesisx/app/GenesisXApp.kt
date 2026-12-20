package io.genesisx.app

import android.app.Application
import coil3.ImageLoader
import coil3.SingletonImageLoader
import coil3.network.okhttp.OkHttpNetworkFetcherFactory
import io.genesisx.app.core.AppModel
import io.genesisx.app.core.L
import io.genesisx.app.core.Secrets
import io.genesisx.app.core.Servers
import io.genesisx.app.core.sharedHttp
import io.genesisx.app.device.DeviceBridge
import io.genesisx.app.widgets.Widgets

class GenesisXApp : Application(), SingletonImageLoader.Factory {
    /** One model for the app's whole life, so a rotated or recreated activity keeps the sign-in and open sockets. */
    lateinit var model: AppModel
        private set

    override fun onCreate() {
        super.onCreate()
        L.init(this)
        Secrets.init(this)
        Servers.init(this)
        DeviceBridge.init(this)
        model = AppModel(this)
        Widgets.schedule(this)
    }

    override fun newImageLoader(context: android.content.Context): ImageLoader =
        ImageLoader.Builder(context).components { add(OkHttpNetworkFetcherFactory(callFactory = { sharedHttp })) }.build()
}
