package com.willlauer.summit.data

import android.content.Context
import android.content.ContextWrapper
import android.content.SharedPreferences
import okhttp3.Interceptor
import okhttp3.MediaType.Companion.toMediaType
import okhttp3.OkHttpClient
import okhttp3.Protocol
import okhttp3.Response
import okhttp3.ResponseBody.Companion.toResponseBody
import java.io.File
import java.io.IOException
import java.lang.reflect.Proxy
import java.nio.file.Files

fun tempDir(): File = Files.createTempDirectory("summit-test").toFile().also { d -> Runtime.getRuntime().addShutdownHook(Thread { d.deleteRecursively() }) }

/** A context with preferences in memory and its own files folder. */
class FakeContext : ContextWrapper(null) {
    private val files = tempDir()
    private val prefs = HashMap<String, SharedPreferences>()
    override fun getApplicationContext(): Context = this
    override fun getFilesDir() = files
    override fun getSharedPreferences(name: String, mode: Int) = prefs.getOrPut(name) { prefsInMemory() }
}

fun prefsInMemory(): SharedPreferences {
    val m = HashMap<String, Any?>()
    lateinit var editor: SharedPreferences.Editor
    editor = Proxy.newProxyInstance(FakeContext::class.java.classLoader, arrayOf(SharedPreferences.Editor::class.java)) { _, f, a ->
        when {
            f.name.startsWith("put") -> { m[a[0] as String] = a[1]; editor }
            f.name == "remove" -> { m.remove(a[0]); editor }
            f.name == "commit" -> true
            else -> null
        }
    } as SharedPreferences.Editor
    return Proxy.newProxyInstance(FakeContext::class.java.classLoader, arrayOf(SharedPreferences::class.java)) { _, f, a ->
        when (f.name) { "edit" -> editor; "contains" -> a[0] in m; "getAll" -> m; else -> if (f.name.startsWith("get")) (if (a[0] in m) m[a[0]] else a[1]) else null }
    } as SharedPreferences
}

/** An [Api] whose requests ("PUT /api/playlists/3", body) are answered by [on]: (status, body), or null for no connection. */
fun fakeApi(on: (String, String) -> Pair<Int, String>?): Api = Api(OkHttpClient.Builder().addInterceptor(Interceptor { chain ->
    val r = chain.request()
    val body = r.body?.let { b -> okio.Buffer().also(b::writeTo).readUtf8() } ?: ""
    val (code, text) = on("${r.method} ${r.url.encodedPath}", body) ?: throw IOException("no connection")
    Response.Builder().request(r).protocol(Protocol.HTTP_1_1).code(code).message("x").body(text.toResponseBody("application/json".toMediaType())).build()
}).build(), "http://mac.test")
