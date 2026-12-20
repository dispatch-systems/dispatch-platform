package com.dspdispatch.relay

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ServerTest {
    private val production = Server(domain = "dispatch.test")
    private val dev = Server(domain = "dev.test")
    private val debug = Server(domain = "dev.test", local = true)

    @Test
    fun productionPairsOnlyWithProductionsDsps() {
        assertTrue(production.accepts("https://bh.dispatch.test"))
        assertTrue(production.accepts("https://bh2.dispatch.test/"))
        assertTrue(production.accepts("https://BH.Dispatch.test"))
        assertFalse(production.accepts("https://bh.elsewhere.test"))
        assertFalse(production.accepts("https://bh.dispatch.test.elsewhere.test"))
    }

    @Test
    fun devPairsOnlyWithDevsDsps() {
        assertTrue(dev.accepts("https://bh.dev.test"))
        assertFalse(dev.accepts("https://bh.dispatch.test"))
        assertFalse(dev.accepts("https://bh.elsewhere.test"))
        assertFalse(dev.accepts("https://bh.dev.test.elsewhere.test"))
    }

    @Test
    fun aBuildWithNoDomainPairsWithNoDsp() {
        val unnamed = Server(domain = "", local = true)
        assertFalse(unnamed.accepts("https://bh."))
        assertFalse(unnamed.accepts("https://bh.dev.test"))
        assertTrue(unnamed.accepts("http://bh.localhost:5180"))
    }

    @Test
    fun onlyADebugBuildPairsWithADevelopmentServer() {
        assertTrue(debug.accepts("http://bh.localhost:5180"))
        assertTrue(debug.accepts("http://bh.localhost"))
        assertTrue(debug.accepts("https://bh.dev.test"))
        assertFalse(debug.accepts("https://bh.elsewhere.test"))
        assertFalse(debug.accepts("http://bh.elsewhere.test"))
        assertFalse(debug.accepts("http://localhost:5180"))
        assertFalse(debug.accepts("http://bh.localhost:5180/api"))
        assertFalse(dev.accepts("http://bh.localhost:5180"))
        assertFalse(production.accepts("http://bh.localhost:5180"))
    }

    @Test
    fun neitherPairsWithWhatIsNotADspAddress() {
        for (server in listOf(production, dev)) {
            assertFalse(server.accepts("https://dispatch.test"))
            assertFalse(server.accepts("https://bh.com"))
            assertFalse(server.accepts("https://dev.test"))
            assertFalse(server.accepts("https://a.b.dispatch.test"))
            assertFalse(server.accepts("https://b.dispatch.test"))
            assertFalse(server.accepts("https://bh-2.dispatch.test"))
            assertFalse(server.accepts("http://bh.dispatch.test"))
            assertFalse(server.accepts("https://bh.dispatch.test:8443"))
            assertFalse(server.accepts("https://someone@bh.dispatch.test"))
            assertFalse(server.accepts("https://bh.dispatch.test/api"))
            assertFalse(server.accepts("https://bh.dispatch.test?x=1"))
            assertFalse(server.accepts("not an address"))
            assertFalse(server.accepts(""))
        }
    }
}
