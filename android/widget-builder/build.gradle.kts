plugins {
    id("aurestia.android.feature")
}

android {
    namespace = "dev.aurestia.widgetbuilder"
}

dependencies {
    implementation(project(":home-blocks"))
    implementation(project(":home-editor"))
    implementation(project(":home-pickers"))
}
