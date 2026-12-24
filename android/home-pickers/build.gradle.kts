plugins {
    id("aurestia.android.feature")
}

android {
    namespace = "dev.aurestia.home.pickers"
}

dependencies {
    implementation(project(":home-stage"))
}
