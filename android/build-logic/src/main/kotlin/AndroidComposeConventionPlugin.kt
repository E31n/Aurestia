import com.android.build.api.dsl.ApplicationExtension
import com.android.build.api.dsl.LibraryExtension
import org.gradle.api.Plugin
import org.gradle.api.Project
import org.gradle.kotlin.dsl.dependencies

class AndroidComposeConventionPlugin : Plugin<Project> {
    override fun apply(target: Project) = with(target) {
        pluginManager.apply("org.jetbrains.kotlin.plugin.compose")

        extensions.findByType(ApplicationExtension::class.java)?.buildFeatures?.compose = true
        extensions.findByType(LibraryExtension::class.java)?.buildFeatures?.compose = true

        val catalog = libs
        dependencies {
            val bom = catalog.findLibrary("androidx-compose-bom").get()
            add("implementation", platform(bom))
            add("implementation", catalog.findLibrary("androidx-compose-runtime").get())
            add("implementation", catalog.findLibrary("androidx-compose-foundation").get())
            add("implementation", catalog.findLibrary("androidx-compose-ui").get())
            add("implementation", catalog.findLibrary("androidx-compose-ui-tooling-preview").get())
            add("implementation", catalog.findLibrary("androidx-compose-material3").get())
            add("debugImplementation", catalog.findLibrary("androidx-compose-ui-tooling").get())
        }
    }
}
