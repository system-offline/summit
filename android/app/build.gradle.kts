plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.plugin.compose")
    id("org.jetbrains.kotlin.plugin.serialization")
}

// Version from git, so every build says which commit it is: 0.1.<commits> (<hash>), "-dirty" if built with uncommitted changes.
fun git(vararg args: String) = providers.exec { commandLine("git", *args) }.standardOutput.asText.get().trim()
val commits = git("rev-list", "--count", "HEAD").toInt()
val describe = git("describe", "--always", "--dirty")

android {
    namespace = "com.willlauer.summit"
    compileSdk = 37
    ndkVersion = "28.2.13676358"  // Summit: Perform's Rust engine (perform/android); AGP installs it when missing

    defaultConfig {
        applicationId = "com.willlauer.summit"
        minSdk = 31
        targetSdk = 37
        // Minutes since 2026: always higher for a newer build (committed or not), so Wi-Fi updates know what's newer.
        versionCode = (System.currentTimeMillis() / 60_000 - 29_455_200).toInt()
        versionName = "0.1.$commits ($describe)"
    }
    buildTypes {
        release {
            isMinifyEnabled = false
            signingConfig = signingConfigs.getByName("debug")  // sideloaded onto one phone
        }
    }
    buildFeatures { compose = true; buildConfig = true }
    sourceSets.getByName("main").jniLibs.directories.add(layout.buildDirectory.dir("perform/jniLibs").get().asFile.path)
    testOptions { unitTests.isReturnDefaultValues = true }
}

// Summit: Perform. Builds the Rust engine (../perform/android, cdylib libperform_jni.so) for arm64-v8a with cargo-ndk
// into build/perform/jniLibs before every build, so a normal app build includes it. Skipped (the app falls back to its
// Kotlin stand-in engine) while the crate doesn't exist yet. Needs rustup + `cargo install cargo-ndk`.
val performDir = rootProject.file("../perform")
val performOut = layout.buildDirectory.dir("perform/jniLibs")
val ndkDir = androidComponents.sdkComponents.ndkDirectory
val buildPerformEngine by tasks.registering(Exec::class) {
    group = "build"
    description = "Builds Summit: Perform's Rust engine for arm64-v8a"
    val manifest = File(performDir, "android/Cargo.toml")
    onlyIf { manifest.exists() }
    inputs.files(fileTree(performDir) { include("**/*.rs", "**/Cargo.toml", "Cargo.lock"); exclude("target/**") })
    outputs.dir(performOut)
    workingDir = performDir
    val cargo = File(System.getProperty("user.home"), ".cargo/bin/cargo").path
    // --link-libcxx-shared: the keylock stretcher is C++, so libc++_shared.so ships next to the engine
    commandLine(cargo, "ndk", "-t", "arm64-v8a", "-P", "31", "--link-libcxx-shared", "-o", performOut.get().asFile.path,
        "build", "--release", "--manifest-path", manifest.path)
    doFirst { environment("ANDROID_NDK_HOME", ndkDir.get().asFile.path) }
}
tasks.named("preBuild") { dependsOn(buildPerformEngine) }

dependencies {
    val composeBom = platform("androidx.compose:compose-bom:2026.09.00")
    implementation(composeBom)
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.material:material-icons-extended")
    implementation("androidx.activity:activity-compose:1.13.0")
    implementation("androidx.navigation:navigation-compose:2.10.2")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.11.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.11.0")
    implementation("androidx.media3:media3-exoplayer:1.11.1")
    implementation("androidx.media3:media3-session:1.11.1")
    implementation("androidx.media3:media3-datasource-okhttp:1.11.1")
    implementation("com.squareup.okhttp3:okhttp:5.5.0")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.12.0")
    implementation("io.coil-kt.coil3:coil-compose:3.6.3")
    implementation("io.coil-kt.coil3:coil-network-okhttp:3.6.3")
    implementation("sh.calvin.reorderable:reorderable:3.1.0")
    testImplementation("junit:junit:4.13.2")
}
