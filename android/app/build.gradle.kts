import com.android.build.api.variant.ApplicationAndroidComponentsExtension

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
}

// The app's version is the server's: the workspace version in the root Cargo.toml.
val gxVersion: String = Regex("""(?m)^version\s*=\s*"([^"]+)"""")
    .find(rootProject.file("../Cargo.toml").readText())?.groupValues?.get(1) ?: "0.0.0"
val gxVersionCode: Int = gxVersion.split('.', '-').take(3).map { it.toIntOrNull() ?: 0 }
    .let { (a, b, c) -> a * 1_000_000 + b * 1_000 + c }

android {
    namespace = "io.genesisx.app"
    compileSdk { version = release(37) }

    defaultConfig {
        applicationId = "io.genesisx.app"
        minSdk = 29
        targetSdk = 37
        versionCode = gxVersionCode
        versionName = gxVersion
    }

    // Release builds are signed when GX_ANDROID_KEYSTORE names a keystore (CI sets it from
    // the repository's secrets); otherwise they stay unsigned.
    val keystore = System.getenv("GX_ANDROID_KEYSTORE")?.takeIf { it.isNotBlank() }
    signingConfigs {
        if (keystore != null) {
            create("release") {
                storeFile = file(keystore)
                storePassword = System.getenv("GX_ANDROID_KEYSTORE_PASSWORD")
                keyAlias = System.getenv("GX_ANDROID_KEY_ALIAS")
                keyPassword = System.getenv("GX_ANDROID_KEY_PASSWORD") ?: System.getenv("GX_ANDROID_KEYSTORE_PASSWORD")
            }
        }
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            if (keystore != null) signingConfig = signingConfigs.getByName("release")
        }
        debug {
            applicationIdSuffix = ".debug"
        }
    }
    buildFeatures { compose = true }
    packaging { resources.excludes += setOf("META-INF/*.kotlin_module", "META-INF/versions/**") }
    testOptions { unitTests.isReturnDefaultValues = true }
}

kotlin { jvmToolchain(21) }

/** Copies what the app shares with the iOS app: fonts, character paint maps, the icon. */
abstract class SharedRes : DefaultTask() {
    @get:InputDirectory abstract val ios: DirectoryProperty
    @get:OutputDirectory abstract val out: DirectoryProperty

    @TaskAction fun run() {
        val o = out.get().asFile
        o.deleteRecursively()
        val res = ios.get().asFile.resolve("App/Resources")
        val font = o.resolve("font").apply { mkdirs() }
        res.resolve("Fonts").listFiles { f -> f.extension == "ttf" }!!.forEach { f ->
            f.copyTo(font.resolve(f.nameWithoutExtension.replace("GeistMono", "geist_mono").replace("Geist", "geist").replace('-', '_').lowercase() + ".ttf"))
        }
        val nodpi = o.resolve("drawable-nodpi").apply { mkdirs() }
        res.resolve("Assets.xcassets/Characters").listFiles { f -> f.name.endsWith(".imageset") }!!.forEach { set ->
            val png = set.listFiles { f -> f.extension == "png" }!!.first()
            png.copyTo(nodpi.resolve("character_" + set.name.removeSuffix(".imageset").replace('-', '_') + ".png"))
        }
        res.resolve("Assets.xcassets/AppIcon.appiconset/icon-1024.png").copyTo(nodpi.resolve("app_icon_full.png"))
    }
}

/** The translations GXKit generates from web/src/i18n, as assets/strings/<lang>.json. */
abstract class SharedAssets : DefaultTask() {
    @get:InputDirectory abstract val ios: DirectoryProperty
    @get:OutputDirectory abstract val out: DirectoryProperty

    @TaskAction fun run() {
        val o = out.get().asFile
        o.deleteRecursively()
        ios.get().asFile.resolve("GXKit/Sources/GXKit/Resources/strings").copyRecursively(o.resolve("strings"))
    }
}

val iosDir = rootProject.layout.projectDirectory.dir("../ios")
val sharedRes = tasks.register<SharedRes>("sharedRes") {
    ios.set(iosDir)
    out.set(layout.buildDirectory.dir("generated/shared/res"))
}
val sharedAssets = tasks.register<SharedAssets>("sharedAssets") {
    ios.set(iosDir)
    out.set(layout.buildDirectory.dir("generated/shared/assets"))
}
extensions.getByType<ApplicationAndroidComponentsExtension>().onVariants { v ->
    v.sources.res?.addGeneratedSourceDirectory(sharedRes, SharedRes::out)
    v.sources.assets?.addGeneratedSourceDirectory(sharedAssets, SharedAssets::out)
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.compose.material3)
    implementation(libs.compose.icons)
    implementation(libs.activity.compose)
    implementation(libs.lifecycle.viewmodel)
    implementation(libs.lifecycle.runtime)
    implementation(libs.lifecycle.process)
    implementation(libs.navigation.compose)
    implementation(libs.core.ktx)
    implementation(libs.browser)
    implementation(libs.glance)
    implementation(libs.glance.material3)
    implementation(libs.health.connect)
    implementation(libs.work)
    implementation(libs.credentials)
    implementation(libs.okhttp)
    implementation(libs.serialization.json)
    implementation(libs.coroutines.android)
    implementation(libs.coil.compose)
    implementation(libs.coil.okhttp)
    debugImplementation(libs.compose.tooling)
    testImplementation(libs.junit)
    testImplementation(libs.coroutines.test)
}
