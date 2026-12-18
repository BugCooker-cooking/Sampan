plugins {
    application
}

dependencies {
    implementation(project(":core"))
}

application {
    mainClass.set("shop.app.ShopApplication")
}
