import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    `kotlin-dsl`
}

val javaMajor = libs.versions.java.get()

java {
    sourceCompatibility = JavaVersion.toVersion(javaMajor)
    targetCompatibility = JavaVersion.toVersion(javaMajor)
}

kotlin {
    compilerOptions {
        jvmTarget.set(JvmTarget.fromTarget(javaMajor))
    }
}

dependencies {
    implementation(libs.android.gradlePlugin)
    implementation(libs.kotlin.gradlePlugin)
    implementation(libs.compose.compiler.gradlePlugin)
}

gradlePlugin {
    plugins {
        register("androidApplication") {
            id = "aurestia.android.application"
            implementationClass = "AndroidApplicationConventionPlugin"
        }
        register("androidLibrary") {
            id = "aurestia.android.library"
            implementationClass = "AndroidLibraryConventionPlugin"
        }
        register("androidCompose") {
            id = "aurestia.android.compose"
            implementationClass = "AndroidComposeConventionPlugin"
        }
        register("androidFeature") {
            id = "aurestia.android.feature"
            implementationClass = "AndroidFeatureConventionPlugin"
        }
    }
}
