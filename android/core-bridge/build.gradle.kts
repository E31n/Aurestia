plugins {
    id("aurestia.android.library")
    alias(libs.plugins.kotlin.serialization)
}

android {
    namespace = "dev.aurestia.bridge"
}

dependencies {
    api(libs.kotlinx.coroutines.android)
    api(libs.kotlinx.serialization.json)
    testImplementation(libs.junit)
    testImplementation(libs.kotlinx.coroutines.test)
}

tasks.withType<Test>().configureEach {
    val golden = rootProject.file("../crates/au-contracts/tests/golden")
    inputs.dir(golden)
    systemProperty("contracts.golden", golden.absolutePath)
}
