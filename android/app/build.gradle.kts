plugins {
    id("aurestia.android.application")
    id("aurestia.android.compose")
}

android {
    namespace = "dev.aurestia.aurestia"

    defaultConfig {
        applicationId = "dev.aurestia.aurestia"
        versionCode = 3
        versionName = "0.0.3"
    }
}

dependencies {
    implementation(project(":core-bridge"))
    implementation(project(":playback"))
    implementation(project(":design"))
    implementation(project(":live"))
    implementation(project(":home-stage"))
    implementation(project(":home-blocks"))
    implementation(project(":home-editor"))
    implementation(project(":home-pickers"))
    implementation(project(":widget-builder"))
    implementation(project(":feature-library"))
    implementation(project(":feature-player"))
    implementation(project(":feature-lyrics"))
    implementation(project(":feature-discover"))
    implementation(project(":feature-settings"))
    implementation(project(":feature-sound"))
    implementation(project(":feature-connect"))
    implementation(project(":offline"))
    implementation(project(":auto"))
    implementation(project(":glance"))

    implementation(libs.androidx.navigation3.runtime)
    implementation(libs.androidx.navigation3.ui)
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)

    testImplementation(project(":testing"))
    testImplementation(libs.junit)
    testImplementation(libs.robolectric)
    testImplementation(libs.androidx.compose.ui.test.junit4)
    debugImplementation(libs.androidx.compose.ui.test.manifest)
    androidTestImplementation(libs.androidx.test.ext.junit)
    androidTestImplementation(libs.androidx.test.runner)
}
