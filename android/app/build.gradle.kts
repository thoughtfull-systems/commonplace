plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

val generated = layout.buildDirectory.dir("generated/bridge")
val bridge by tasks.registering(Exec::class) {
    commandLine("sh", "$rootDir/build-native.sh", generated.get().asFile)
    val sdk = androidComponents.sdkComponents.sdkDirectory
    val ndk = androidComponents.sdkComponents.ndkDirectory
    doFirst {
        environment("ANDROID_HOME", sdk.get().asFile)
        environment("ANDROID_NDK_HOME", ndk.get().asFile)
    }
    inputs.files("../../Cargo.toml", "../../Cargo.lock", "../../core/Cargo.toml")
    inputs.dir("../../core/src")
    inputs.files("$rootDir/build-native.sh", "$rootDir/uniffi.toml")
    outputs.dir(generated)
}

android {
    namespace = "systems.thoughtfull.commonplace"
    compileSdk = 36
    ndkVersion = "28.2.13676358"
    buildToolsVersion = "36.0.0"
    defaultConfig {
        applicationId = "systems.thoughtfull.commonplace.next"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }
    buildTypes {
        debug { applicationIdSuffix = ".dev" }
    }
    buildFeatures { compose = true }
    sourceSets["test"].resources.srcDir("../../core/tests/fixtures")
    sourceSets["main"].apply {
        java.srcDir(generated.map { it.dir("kotlin") })
        jniLibs.srcDir(generated.map { it.dir("jniLibs") })
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin { jvmToolchain(17) }
tasks.named("preBuild") { dependsOn(bridge) }

dependencies {
    val compose = platform("androidx.compose:compose-bom:2025.10.01")
    implementation(compose)
    androidTestImplementation(compose)
    implementation("androidx.activity:activity-compose:1.11.0")
    implementation("androidx.compose.foundation:foundation")
    implementation("androidx.compose.material3:material3")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.core:core-ktx:1.17.0")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.9.4")
    implementation("androidx.work:work-runtime-ktx:2.10.5")
    implementation("net.java.dev.jna:jna:5.18.1@aar")
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
    testRuntimeOnly("net.java.dev.jna:jna:5.18.1@jar")
    androidTestImplementation("androidx.test.ext:junit:1.3.0")
    androidTestImplementation("androidx.test:runner:1.7.0")
    androidTestImplementation("androidx.compose.ui:ui-test-junit4")
    debugImplementation("androidx.compose.ui:ui-test-manifest")
}

// Exercise the same Kotlin interface on the build host even without an emulator.
tasks.withType<Test>().configureEach {
    val host = System.getenv("COMMONPLACE_HOST_LIB") ?: generated.get().dir("host").asFile.path
    systemProperty("jna.library.path", host)
    System.getenv("COMMONPLACE_TEST_CLI")?.takeIf { it.isNotBlank() }?.let { inputs.file(it) }
    inputs.files(fileTree(host) { include("*commonplace_core*") })
}
