plugins {
    id("aurestia.android.library")
}

android {
    namespace = "dev.aurestia.live"
}

dependencies {
    implementation(project(":core-bridge"))
}
