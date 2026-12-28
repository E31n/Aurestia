plugins {
    id("aurestia.android.feature")
}

android {
    namespace = "dev.aurestia.home.stage"
    sourceSets.getByName("main").res.srcDir("../../assets/backgrounds")
}

dependencies {
    implementation(libs.coil.compose)
    testImplementation(libs.junit)
}
