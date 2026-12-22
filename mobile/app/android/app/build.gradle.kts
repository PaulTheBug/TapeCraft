plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

android {
    namespace = "app.tapecraft.tapecraft"
    compileSdk = flutter.compileSdkVersion
    ndkVersion = flutter.ndkVersion

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        applicationId = "app.tapecraft.tapecraft"
        minSdk = flutter.minSdkVersion
        targetSdk = flutter.targetSdkVersion
        // Uses the version code from pubspec.yaml. When using split APKs, 1000 * ABI_VERSION
        // is added automatically by Flutter. (https://developer.android.com/studio/build/configure-apk-splits#configure-APK-versions)
        // You can force using the value of versionCode by specifying the `-P force-version-code-ignoring-abi=true`
        // flag during build.
        versionCode = flutter.versionCode
        versionName = flutter.versionName
    }

    buildTypes {
        release {
            // TODO: Add your own signing config for the release build.
            // Signing with the debug keys for now, so `flutter run --release` works.
            signingConfig = signingConfigs.getByName("debug")
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}

// Builds the Rust label engine (../../native) for every Android ABI into jniLibs,
// so `flutter build apk` / `flutter run` always ship an up-to-date libtapecraft_ffi.so.
// Needs `cargo` and `cargo-ndk` on PATH and the Rust Android targets installed.
val cargoNdk by tasks.registering(Exec::class) {
    val nativeDir = rootProject.file("../../native")
    val jniLibs = file("src/main/jniLibs")
    workingDir = nativeDir
    environment("ANDROID_NDK_HOME", android.ndkDirectory.absolutePath)
    commandLine(
        "cargo", "ndk",
        "-t", "arm64-v8a", "-t", "armeabi-v7a", "-t", "x86_64",
        "--platform", "24",
        "-o", jniLibs.absolutePath,
        "build", "--release",
    )
    inputs.dir(nativeDir.resolve("src"))
    inputs.dir(rootProject.file("../../../core/src"))
    inputs.dir(rootProject.file("../../../assets"))
    outputs.dir(jniLibs)
}

tasks.named("preBuild") { dependsOn(cargoNdk) }
