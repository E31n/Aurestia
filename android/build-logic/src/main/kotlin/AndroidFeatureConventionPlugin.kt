import org.gradle.api.Plugin
import org.gradle.api.Project
import org.gradle.kotlin.dsl.dependencies

class AndroidFeatureConventionPlugin : Plugin<Project> {
    override fun apply(target: Project) = with(target) {
        pluginManager.apply("aurestia.android.library")
        pluginManager.apply("aurestia.android.compose")

        dependencies {
            add("implementation", project(":design"))
            add("implementation", project(":core-bridge"))
        }
    }
}
