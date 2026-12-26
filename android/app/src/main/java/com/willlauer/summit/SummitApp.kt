package com.willlauer.summit

import android.app.Application
import androidx.annotation.OptIn
import androidx.media3.common.util.UnstableApi
import androidx.media3.database.StandaloneDatabaseProvider
import androidx.media3.datasource.cache.LeastRecentlyUsedCacheEvictor
import androidx.media3.datasource.cache.NoOpCacheEvictor
import androidx.media3.datasource.cache.SimpleCache
import coil3.ImageLoader
import coil3.PlatformContext
import coil3.SingletonImageLoader
import coil3.disk.DiskCache
import coil3.disk.directory
import coil3.network.okhttp.OkHttpNetworkFetcherFactory
import coil3.request.crossfade
import com.willlauer.summit.data.Api
import com.willlauer.summit.data.Repo
import com.willlauer.summit.playback.PlayerConnection
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch
import okhttp3.OkHttpClient
import java.io.File
import java.util.concurrent.TimeUnit

class SummitApp : Application(), SingletonImageLoader.Factory {
    val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    val http: OkHttpClient by lazy {
        OkHttpClient.Builder().addInterceptor(com.willlauer.summit.data.LanTokenInterceptor()).connectTimeout(8, TimeUnit.SECONDS).readTimeout(30, TimeUnit.SECONDS).retryOnConnectionFailure(true).build()
    }
    lateinit var repo: Repo
    /** No activity has started in this process yet (MainActivity shows the landing page on a fresh home-screen start). */
    var freshStart = true
    lateinit var player: PlayerConnection

    @get:OptIn(UnstableApi::class)
    private val cacheDb by lazy { StandaloneDatabaseProvider(this) }
    @get:OptIn(UnstableApi::class)
    val mediaCache: SimpleCache by lazy {  // songs heard recently and the next few queued: 1 GB, least recently used goes
        SimpleCache(File(cacheDir, "media"), LeastRecentlyUsedCacheEvictor(1L shl 30), cacheDb)
    }
    @get:OptIn(UnstableApi::class)
    val offlineCache: SimpleCache by lazy {  // the newest 6 GB of the library (playback.OfflineSync), kept until it leaves the set
        SimpleCache(File(filesDir, "offline"), NoOpCacheEvictor(), cacheDb)
    }

    override fun onCreate() {
        super.onCreate()
        com.willlauer.summit.data.Lan.init(this)
        repo = Repo(this, Api(http, Repo.DEFAULT_SERVER), scope)
        player = PlayerConnection(this, repo, scope)
        player.connect()
        scope.launch {
            repo.lib.filterNotNull().first(); player.onLibrary()
            repo.status.first { it !is com.willlauer.summit.data.Status.Loading }  // card mode is known by now: it never streams
            com.willlauer.summit.playback.OfflineSync.start(this@SummitApp)
        }
        com.willlauer.summit.playback.Streaming.init(this, listOf(offlineCache, mediaCache))
        com.willlauer.summit.playback.OfflineSync.watchWifi(this)
        com.willlauer.summit.data.Lan.watchWifi(this)
        com.willlauer.summit.data.Card.watch(this) { if (!repo.local) repo.refresh() }
        repo.refresh()
    }

    override fun newImageLoader(context: PlatformContext): ImageLoader = ImageLoader.Builder(context)
        .components { add(OkHttpNetworkFetcherFactory(callFactory = { http })) }
        .diskCache { DiskCache.Builder().directory(File(cacheDir, "art")).maxSizeBytes(256L shl 20).build() }
        .crossfade(true)
        .build()
}
