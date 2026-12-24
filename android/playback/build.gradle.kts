plugins {
    id("aurestia.android.library")
}

android {
    namespace = "dev.aurestia.playback"
}

dependencies {
    implementation(project(":core-bridge"))
}
