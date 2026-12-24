plugins {
    id("aurestia.android.library")
}

android {
    namespace = "dev.aurestia.testing"
}

dependencies {
    implementation(project(":core-bridge"))
}
