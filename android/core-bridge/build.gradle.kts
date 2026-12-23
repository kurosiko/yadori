plugins { alias(libs.plugins.android.library) }

android {
    namespace = "io.github.kurosiko.yadori.bridge"
    compileSdk = 37
    ndkVersion = libs.versions.ndk.get()
    defaultConfig {
        minSdk = 29
        consumerProguardFiles("consumer-rules.pro")
    }
    testOptions { unitTests.isReturnDefaultValues = true }
    sourceSets["main"].kotlin.srcDir("generated/uniffi")
}

dependencies {
    implementation("${libs.jna.get()}@aar")
    implementation(libs.androidx.annotation)
    testImplementation(libs.junit)
    testRuntimeOnly("${libs.jna.get()}@jar")
}

tasks.withType<Test>().configureEach {
    val hostLibs = rootProject.file("../target/debug")
    inputs.files(fileTree(hostLibs) { include("*yadori_ffi.*") })
    systemProperty("jna.library.path", hostLibs.absolutePath)
}
