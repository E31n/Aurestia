plugins {
    id("aurestia.android.library")
}

android {
    namespace = "dev.aurestia.auto"
}

dependencies {
    implementation(project(":core-bridge"))
}
