plugins {
    id("aurestia.android.application")
    id("aurestia.android.compose")
}

android {
    namespace = "dev.aurestia.aurestia"

    defaultConfig {
        applicationId = "dev.aurestia.aurestia"
        versionCode = 6
        versionName = "0.1.1"
    }
}

val checkout = rootProject.projectDir.parentFile
val python = if (System.getProperty("os.name").startsWith("Windows", ignoreCase = true)) "python" else "python3"
listOf("debug", "release").forEach { variant ->
    val suffix = variant.replaceFirstChar { it.uppercaseChar() }
    val assets = layout.buildDirectory.dir("generated/notices/$variant").get().asFile
    val generate = tasks.register<Exec>("generate${suffix}Notices") {
        // Cargo populates its local cache first. The collector never fetches other targets.
        dependsOn(":core-bridge:cargoNdk$suffix")
        workingDir(checkout)
        commandLine(python, "tools/release.py", "notices", "android", "--out", assets.absolutePath)
        outputs.dir(assets)
        // The cache may gain licence files without a lockfile change.
        outputs.upToDateWhen { false }
    }
    android.sourceSets.maybeCreate(variant).assets.directories.add(assets.path)
    tasks.matching { it.name == "pre${suffix}Build" }.configureEach { dependsOn(generate) }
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
    testImplementation(libs.kotlinx.coroutines.test)
    testImplementation(libs.androidx.compose.ui.test.junit4)
    debugImplementation(libs.androidx.compose.ui.test.manifest)
    androidTestImplementation(libs.androidx.test.ext.junit)
    androidTestImplementation(libs.androidx.test.runner)
}
