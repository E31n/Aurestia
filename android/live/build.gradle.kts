plugins {
    id("aurestia.android.library")
    id("aurestia.android.compose")
}

android {
    namespace = "dev.aurestia.live"
}

dependencies {
    implementation(project(":core-bridge"))
}
