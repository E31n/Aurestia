plugins {
    id("aurestia.android.library")
    id("aurestia.android.compose")
}

android {
    namespace = "dev.aurestia.glance"
}

dependencies {
    implementation(project(":core-bridge"))
}
