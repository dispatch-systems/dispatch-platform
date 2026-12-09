package com.dspdispatch.relay.setup

import java.io.File
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class MakerScreensTest {
    // Every maker `MakerScreens` names, read where it names them: a maker added there is checked here.
    private val makers = Regex("""^ {8}"([^"]+)" to """, RegexOption.MULTILINE)
        .findAll(File("src/main/kotlin/com/dspdispatch/relay/setup/MakerScreens.kt").readText())
        .map { it.groupValues[1] }
        .toList()
    private val controls = makers.flatMap(MakerScreens::controls)

    @Test
    fun `finds a maker's controls whatever the case Android gives its name in`() {
        assertEquals(MakerScreens.controls("samsung"), MakerScreens.controls(" Samsung "))
        assertTrue(MakerScreens.controls("Xiaomi").first().screens.first().startsWith("com.miui.securitycenter/"))
    }

    @Test
    fun `has none for a maker that adds no control of its own`() {
        assertEquals(emptyList<Control>(), MakerScreens.controls("Google"))
    }

    @Test
    fun `offers Xiaomi's autostart and its battery saver each on its own`() {
        val xiaomi = MakerScreens.controls("xiaomi")
        assertEquals(listOf("autostart", "battery_saver"), xiaomi.map(Control::name))
        assertEquals("com.miui.powerkeeper", xiaomi.last().screens.single().substringBefore('/'))
        // Its battery saver sets one app's policy, so it's told this one; Autostart lists them all.
        assertEquals(listOf(false, true), xiaomi.map(Control::forTheApp))
    }

    @Test
    fun `opens Samsung's Never sleeping apps by its documented action, its screens after`() {
        val samsung = MakerScreens.controls("samsung").single()
        assertEquals(
            Action("com.samsung.android.lool", "com.samsung.android.sm.ACTION_OPEN_CHECKABLE_LISTACTIVITY", mapOf("activity_type" to 2)),
            samsung.action,
        )
        assertTrue(samsung.screens.isNotEmpty())
    }

    @Test
    fun `has controls for each maker it names`() {
        assertTrue(makers.toString(), "samsung" in makers && "hmd global" in makers)
        makers.forEach { assertTrue(it, MakerScreens.controls(it).isNotEmpty()) }
    }

    @Test
    fun `names each control once per maker`() {
        makers.forEach { maker -> MakerScreens.controls(maker).map(Control::name).let { assertEquals(maker, it.distinct(), it) } }
    }

    @Test
    fun `names each screen as package and class`() {
        controls.flatMap(Control::screens).forEach { assertTrue(it, Regex("[\\w.]+/[\\w.]+").matches(it)) }
    }

    @Test
    fun `can see each maker's package, as the manifest's queries let it`() {
        val manifest = File("src/main/AndroidManifest.xml").readText()
        val queried = Regex("<package android:name=\"([^\"]+)\"").findAll(manifest).map { it.groupValues[1] }.toSet()
        val needed = (controls.flatMap(Control::screens).map { it.substringBefore('/') } + controls.mapNotNull { it.action?.pkg }).toSet()
        assertEquals(needed, queried)
    }
}
