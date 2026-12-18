val shopVersion: String by project

subprojects {
    apply(plugin = "java")
    group = "shop"
    version = shopVersion

    java {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    tasks.withType<JavaCompile> {
        options.encoding = "UTF-8"
    }

    tasks.named<Test>("test") {
        useJUnitPlatform()
        systemProperty("shop.mode", "test")
    }
}
