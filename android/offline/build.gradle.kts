plugins {
    id("aurestia.android.library")
}

android {
    namespace = "dev.aurestia.offline"
}

dependencies {
    implementation(project(":core-bridge"))
}
