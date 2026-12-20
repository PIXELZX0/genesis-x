package io.genesisx.app.ui

import android.content.Context
import android.hardware.biometrics.BiometricManager
import android.hardware.biometrics.BiometricPrompt
import android.os.Build
import android.os.CancellationSignal
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlin.coroutines.resume

/** Asks for the fingerprint, face or screen lock before a secret shows (as Face ID does on iOS). */
object Biometrics {
    suspend fun confirm(context: Context, title: String): Boolean {
        val km = context.getSystemService(android.app.KeyguardManager::class.java)
        // A phone without a screen lock has nothing to ask.
        if (km?.isDeviceSecure != true) return true
        return suspendCancellableCoroutine { cont ->
            val b = BiometricPrompt.Builder(context).setTitle(title)
            if (Build.VERSION.SDK_INT >= 30) b.setAllowedAuthenticators(BiometricManager.Authenticators.BIOMETRIC_WEAK or BiometricManager.Authenticators.DEVICE_CREDENTIAL)
            else @Suppress("DEPRECATION") b.setDeviceCredentialAllowed(true)
            val cancel = CancellationSignal()
            cont.invokeOnCancellation { cancel.cancel() }
            b.build().authenticate(cancel, context.mainExecutor, object : BiometricPrompt.AuthenticationCallback() {
                override fun onAuthenticationSucceeded(result: BiometricPrompt.AuthenticationResult?) { if (cont.isActive) cont.resume(true) }
                override fun onAuthenticationError(errorCode: Int, errString: CharSequence?) { if (cont.isActive) cont.resume(false) }
            })
        }
    }
}
