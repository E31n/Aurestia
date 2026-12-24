plugins {
    id("aurestia.android.library")
    id("aurestia.android.compose")
}

android {
    namespace = "dev.aurestia.design"
}

dependencies {
    implementation(project(":core-bridge"))
}
