package com.dspdispatch.relay

import android.Manifest
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import androidx.lifecycle.lifecycleScope
import androidx.lifecycle.repeatOnLifecycle
import com.dspdispatch.relay.pairing.PairingLink
import com.dspdispatch.relay.pairing.Standing
import com.dspdispatch.relay.setup.Fixes
import com.dspdispatch.relay.setup.Step
import com.dspdispatch.relay.texts.Today
import com.dspdispatch.relay.ui.CameraScreen
import com.dspdispatch.relay.ui.ConnectedScreen
import com.dspdispatch.relay.ui.Page
import com.dspdispatch.relay.ui.PairScreen
import com.dspdispatch.relay.ui.RemovedScreen
import com.dspdispatch.relay.ui.ScanScreen
import com.dspdispatch.relay.ui.SetupScreen
import com.dspdispatch.relay.ui.StartScreen
import com.dspdispatch.relay.ui.StepScreen
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.launch

/**
 * The app's one screen at a time: pairing while unpaired or removed, then Set up and its guided
 * walk, then the relay's state, from which a step undone is walked again. A pairing link opens it
 * too, as the phone's own camera app offers one from the code's QR, and pairs once the person
 * confirms the DSP's address: any web page or text can hold such a link.
 */
class MainActivity : ComponentActivity() {
    private var scanning by mutableStateOf(false)
    private var cameraAllowed by mutableStateOf(false)

    /** A link read while the app asks to read the phone's number, which goes with pairing. */
    private var waiting: PairingLink? = null

    /** A link that opened the app, waiting on the person to confirm its DSP. */
    private var offered by mutableStateOf<PairingLink?>(null)

    private val numberThenPair = registerForActivityResult(ActivityResultContracts.RequestPermission()) {
        waiting?.let(relay::pair)
        waiting = null
    }
    private val camera = registerForActivityResult(ActivityResultContracts.RequestMultiplePermissions()) {
        cameraAllowed = allowed(Manifest.permission.CAMERA)
    }
    private val fixes = Fixes(this)

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        scanning = savedInstanceState?.getBoolean(SCANNING) ?: false
        waiting = savedInstanceState?.getString(WAITING)?.let(PairingLink::parse)
        offered = savedInstanceState?.getString(OFFERED)?.let(PairingLink::parse)
        if (savedInstanceState == null) opened(intent)
        // Android's confirmation of an update it won't install without the person, shown while the app is.
        lifecycleScope.launch {
            repeatOnLifecycle(Lifecycle.State.STARTED) {
                relay.installer.confirm.filterNotNull().collect {
                    relay.installer.asked()
                    startActivity(it)
                }
            }
        }
        setContent {
            val standing by relay.pairings.standing.collectAsStateWithLifecycle()
            val link by relay.connection.link.collectAsStateWithLifecycle()
            val attempt by relay.attempting.collectAsStateWithLifecycle()
            val items by relay.setup.items.collectAsStateWithLifecycle()
            val walk by relay.setup.walk.collectAsStateWithLifecycle()
            val finished by relay.setup.finished.collectAsStateWithLifecycle()
            val today by relay.texts.today.collectAsStateWithLifecycle(Today())
            val mmsWhenBusy by relay.texts.mmsWhenBusy.on.collectAsStateWithLifecycle()
            val pairing = attempt == Attempt.Pairing
            val problem = (attempt as? Attempt.Failed)?.problem
            val now = standing
            val offer = offered
            // A walk kept from before Android ended the app shows once the steps are checked again.
            val place = items?.let { walk?.at(it) }
            when {
                now is Standing.Pairing && place != null -> StepScreen(place, fixes::apply, relay.setup::stop)
                now is Standing.Pairing && walk != null && items == null -> Page {}
                now is Standing.Pairing && !finished -> SetupScreen(now.paired, ::startWalk)
                now is Standing.Pairing -> ConnectedScreen(
                    now.paired,
                    link,
                    today,
                    items?.firstOrNull { !it.done },
                    ::startWalk,
                    mmsWhenBusy,
                    relay.texts.mmsWhenBusy::set,
                )
                offer != null -> PairScreen(offer.address, { confirm(offer) }) { offered = null }
                scanning && !cameraAllowed -> CameraScreen(::askForCamera) { scanning = false }
                scanning -> ScanScreen(::read) { scanning = false }
                now is Standing.Removed -> RemovedScreen(now.dsp, ::scan, pairing, problem)
                else -> StartScreen(::scan, pairing, problem)
            }
        }
    }

    override fun onResume() {
        super.onResume()
        cameraAllowed = allowed(Manifest.permission.CAMERA)
        // While shown, Android lets the app start the relay: each time, as it may not run yet, and
        // its notification shows only once notifications are allowed.
        if (relay.pairings.standing.value is Standing.Pairing) RelayService.start(this)
        lifecycleScope.launch { relay.setup.check() }
    }

    override fun onSaveInstanceState(outState: Bundle) {
        super.onSaveInstanceState(outState)
        outState.putBoolean(SCANNING, scanning)
        waiting?.let { outState.putString(WAITING, it.text) }
        offered?.let { outState.putString(OFFERED, it.text) }
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        opened(intent)
    }

    private fun startWalk() {
        lifecycleScope.launch { relay.setup.start() }
    }

    private fun opened(intent: Intent) {
        if (intent.action == Notifications.UPDATE) return update()
        intent.data?.toString()?.let(::offer)
    }

    /**
     * The person tapped the update's notification: installs the newer version from the paired DSP,
     * showing Android's confirmation; or first opens Install updates, as Set up has it, while Android
     * doesn't let the app install them.
     */
    private fun update() {
        val paired = (relay.pairings.standing.value as? Standing.Pairing)?.paired ?: return
        val notAllowed = relay.setup.items.value?.firstOrNull { it.step == Step.INSTALL_UPDATES && !it.done }
        val fix = notAllowed?.fix
        if (fix != null) fixes.apply(notAllowed, fix) else relay.updates.install(paired.site)
    }

    private fun scan() {
        relay.again()
        scanning = true
        if (!cameraAllowed) askForCamera()
    }

    private fun askForCamera() = camera.launch(arrayOf(Manifest.permission.CAMERA, Manifest.permission.READ_PHONE_NUMBERS))

    /** What the app's scanner read: pairs with the DSP it names, if this build pairs with it. */
    private fun read(text: String) {
        if (busy()) return
        scanning = false
        relay.read(text)?.let(::pair)
    }

    /** What a link that opened the app held: asks to pair with the DSP it names, if this build pairs with it. */
    private fun offer(text: String) {
        if (busy()) return
        scanning = false
        relay.again()
        offered = relay.read(text)
    }

    /** The person confirmed [link], the DSP shown: a tap on one another link has since replaced does nothing. */
    private fun confirm(link: PairingLink) {
        if (offered != link) return
        offered = null
        if (!busy()) pair(link)
    }

    private fun busy() = relay.attempting.value == Attempt.Pairing || relay.pairings.standing.value is Standing.Pairing

    private fun pair(link: PairingLink) {
        if (allowed(Manifest.permission.READ_PHONE_NUMBERS)) {
            relay.pair(link)
        } else {
            waiting = link
            numberThenPair.launch(Manifest.permission.READ_PHONE_NUMBERS)
        }
    }

    private fun allowed(permission: String) =
        ContextCompat.checkSelfPermission(this, permission) == PackageManager.PERMISSION_GRANTED

    private companion object {
        const val SCANNING = "scanning"
        const val WAITING = "waiting"
        const val OFFERED = "offered"
    }
}
