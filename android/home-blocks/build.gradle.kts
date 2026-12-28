plugins {
    id("aurestia.android.feature")
}

android {
    namespace = "dev.aurestia.home.blocks"
}

dependencies {
    implementation(project(":home-stage"))
    implementation(project(":live"))
    testImplementation(libs.junit)
}
