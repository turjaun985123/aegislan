plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
}

android {
    namespace = "com.aegislan.app"
    compileSdk = 35

    defaultConfig {
        applicationId = "com.aegislan.app"
        minSdk = 26
        targetSdk = 35
        versionCode = 13
        versionName = "2.5.2"
    }

    // v2.1.0: per-ABI release APKs (arm64-v8a for modern 64-bit phones,
    // armeabi-v7a for older 32-bit phones) plus a universal APK that runs
    // on both. versionCode scheme (see the androidComponents block below):
    // base versionCode 13, +1000 for armeabi-v7a (1013), +2000 for
    // arm64-v8a (2013), +3000 for universal (3013). Every variant of a
    // release therefore has a unique, monotonically increasing code, and
    // any v2.5.2 APK updates an older install in place. (v2.5.1 shipped
    // codes 1011/2011/3011 by mistake — its per-ABI override kept the
    // old base; v2.5.2 fixes the override.)
    splits {
        abi {
            isEnable = true
            reset()
            include("arm64-v8a", "armeabi-v7a")
            isUniversalApk = true
        }
    }

    signingConfigs {
        create("release") {
            val storePath = System.getenv("RELEASE_STORE_FILE")
            if (!storePath.isNullOrBlank()) {
                storeFile = file(storePath)
                storePassword = System.getenv("RELEASE_STORE_PASSWORD")
                keyAlias = System.getenv("RELEASE_KEY_ALIAS")
                keyPassword = System.getenv("RELEASE_KEY_PASSWORD")
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            isShrinkResources = false
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            val releaseConfig = signingConfigs.getByName("release")
            if (releaseConfig.storeFile != null) {
                signingConfig = releaseConfig
            }
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions {
        jvmTarget = "17"
    }
    buildFeatures {
        compose = true
        buildConfig = true
    }
    packaging {
        resources {
            excludes += "/META-INF/{AL2.0,LGPL2.1}"
        }
    }
}

// Per-ABI versionCode offsets for the splits configured above.
androidComponents {
    onVariants { variant ->
        variant.outputs.forEach { output ->
            // Compare the filter type by name: the strongly-typed enum lives
            // in AGP's FilterConfiguration API and its location shifts
            // between AGP releases; the name "ABI" is stable.
            val abi = output.filters
                .find { it.filterType.name == "ABI" }
                ?.identifier
            val offset = when (abi) {
                "armeabi-v7a" -> 1000
                "arm64-v8a" -> 2000
                else -> 3000  // universal APK (no ABI filter)
            }
            output.versionCode.set(13 + offset)
        }
    }
}

dependencies {
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.lifecycle.runtime.ktx)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.activity.compose)
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.ui.graphics)
    implementation(libs.androidx.compose.ui.tooling.preview)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.compose.material.icons.extended)
    implementation(libs.okhttp)
    implementation(libs.coil.compose)
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.androidx.camera.core)
    implementation(libs.androidx.camera.camera2)
    implementation(libs.androidx.camera.lifecycle)
    implementation(libs.androidx.camera.view)
    implementation(libs.zxing.core)
    debugImplementation(libs.androidx.compose.ui.tooling)
    testImplementation(libs.junit)
}
