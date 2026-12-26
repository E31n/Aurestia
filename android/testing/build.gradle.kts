plugins {
    id("aurestia.android.library")
}

android {
    namespace = "dev.aurestia.testing"
}

dependencies {
    api(project(":core-bridge"))
}
