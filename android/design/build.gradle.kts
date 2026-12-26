plugins {
    id("aurestia.android.library")
    id("aurestia.android.compose")
}

android { namespace = "dev.aurestia.design" }

dependencies {
    api(project(":core-bridge"))
    implementation(libs.coil.compose)
    implementation(libs.haze)
    implementation("dev.chrisbanes.haze:haze-blur:${libs.versions.haze.get()}")
    implementation(libs.androidx.activity.compose)
    debugImplementation(project(":testing"))
    testImplementation(project(":testing"))
    testImplementation(libs.junit)
    testImplementation(libs.robolectric)
    testImplementation(libs.androidx.compose.ui.test.junit4)
    debugImplementation(libs.androidx.compose.ui.test.manifest)
}

tasks.withType<Test>().configureEach {
    systemProperty("design.root", rootProject.projectDir.parentFile.absolutePath)
}
