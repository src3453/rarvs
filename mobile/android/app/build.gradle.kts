import org.apache.tools.ant.taskdefs.condition.Os

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

val ndkRelease = "29.0.14206865"
val minApi = 29

android {
    namespace = "dev.rarvs.camera"
    compileSdk = 35
    ndkVersion = ndkRelease

    defaultConfig {
        applicationId = "dev.rarvs.camera"
        minSdk = minApi
        targetSdk = 35
        versionCode = 1
        versionName = "0.1.0"
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
    sourceSets["main"].jniLibs.srcDir(layout.buildDirectory.dir("rustJniLibs"))
    sourceSets["main"].assets.srcDir(layout.buildDirectory.dir("drawerAssets"))
}

dependencies {
    val cameraX = "1.4.2"
    implementation("androidx.camera:camera-camera2:$cameraX")
    implementation("androidx.camera:camera-lifecycle:$cameraX")
    implementation("androidx.activity:activity-ktx:1.10.1")
}

val repoRoot = rootDir.resolve("../..").canonicalFile
val windows = Os.isFamily(Os.FAMILY_WINDOWS)

// Build the Rust library (crates/rarvs-mobile) for each ABI. Always optimized:
// a debug build of the signal simulation is far too slow for live video.
val abis = mapOf("arm64-v8a" to "aarch64-linux-android", "x86_64" to "x86_64-linux-android")

val rustBuilds = abis.map { (abi, triple) ->
    val build = tasks.register<Exec>("cargoBuild_$abi") {
        val host = if (windows) "windows-x86_64" else if (Os.isFamily(Os.FAMILY_MAC)) "darwin-x86_64" else "linux-x86_64"
        val bin = android.sdkDirectory.resolve("ndk/$ndkRelease/toolchains/llvm/prebuilt/$host/bin")
        val clang = bin.resolve("$triple$minApi-clang" + if (windows) ".cmd" else "").absolutePath
        val env = triple.replace('-', '_')
        workingDir = repoRoot
        environment("CARGO_TARGET_${env.uppercase()}_LINKER", clang)
        environment("CC_$env", clang)
        environment("AR_$env", bin.resolve("llvm-ar" + if (windows) ".exe" else "").absolutePath)
        commandLine("cargo", "build", "--release", "-p", "rarvs-mobile", "--features", "gpu", "--target", triple)
    }
    tasks.register<Copy>("copyRust_$abi") {
        dependsOn(build)
        from(repoRoot.resolve("target/$triple/release/librarvs_mobile.so"))
        into(layout.buildDirectory.dir("rustJniLibs/$abi"))
    }
}

// The settings drawer (mobile/drawer), built with the repository's Vite.
val drawerBuild = tasks.register<Exec>("drawerBuild") {
    workingDir = repoRoot
    commandLine("node", "node_modules/vite/bin/vite.js", "build", "--config", "mobile/drawer/vite.config.js")
}

tasks.named("preBuild") { dependsOn(rustBuilds, drawerBuild) }
