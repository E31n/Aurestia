plugins {
    id("aurestia.android.feature")
}

android {
    namespace = "dev.aurestia.home.editor"
}

dependencies {
    implementation(project(":home-stage"))
}
