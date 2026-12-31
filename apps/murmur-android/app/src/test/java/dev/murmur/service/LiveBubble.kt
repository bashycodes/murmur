package dev.murmur.service

import android.app.KeyguardManager
import android.app.NotificationManager
import android.content.ComponentName
import android.content.Intent
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.hardware.Sensor
import android.hardware.SensorManager
import android.os.Looper
import android.provider.Settings
import android.view.Gravity
import android.view.View
import android.view.WindowManager
import android.widget.TextView
import dev.murmur.MurmurApp
import dev.murmur.bubble.BubbleOverlay
import dev.murmur.bubble.BubblePresence
import dev.murmur.session.DictationController
import dev.murmur.session.DictationState
import kotlinx.coroutines.flow.MutableStateFlow
import org.junit.After
import org.junit.Before
import org.robolectric.Robolectric
import org.robolectric.RuntimeEnvironment
import org.robolectric.Shadows.shadowOf
import org.robolectric.android.controller.ServiceController
import org.robolectric.annotation.Config
import org.robolectric.shadows.ShadowSensor
import org.robolectric.shadows.ShadowSettings
import org.robolectric.util.ReflectionHelpers
import java.io.File

/** The real service with its bubble over a made-up video app, without the accessibility service. */
abstract class LiveBubble {
    protected val ctx get() = RuntimeEnvironment.getApplication()
    protected val app get() = MurmurApp.of(ctx)
    protected val looper get() = shadowOf(Looper.getMainLooper())
    protected val keyguard get() = shadowOf(ctx.getSystemService(KeyguardManager::class.java))
    protected val notes get() = shadowOf(ctx.getSystemService(NotificationManager::class.java))
    protected var service: ServiceController<MurmurService>? = null

    @Before fun phone() {
        ShadowSettings.setCanDrawOverlays(true)
        Settings.Secure.putString(
            ctx.contentResolver, Settings.Secure.ENABLED_ACCESSIBILITY_SERVICES,
            ComponentName(ctx, MurmurAccessibilityService::class.java).flattenToString(),
        )
        shadowOf(ctx.getSystemService(SensorManager::class.java)).addSensor(ShadowSensor.newInstance(Sensor.TYPE_ACCELEROMETER))
        shadowOf(ctx.packageManager).installPackage(PackageInfo().apply {
            packageName = VIDEO
            applicationInfo = ApplicationInfo().apply { packageName = VIDEO; name = "Example Video"; nonLocalizedLabel = "Example Video" }
        })
    }

    @After fun tidy() {
        service?.destroy()
        FrontApp.now.value = FrontApp.Now(); FrontApp.recheck = {}
        app.bubbleAnywhere.value = false
        keyguard.setKeyguardLocked(false)
        app.settings.save(app.settings.load().copy(userDenylist = emptySet(), shakeToReveal = true))
    }

    /** What the accessibility service says of [pkg] in front, now and after the hidden apps changed. */
    protected fun inFront(pkg: String?, home: Boolean = false) {
        val see = {
            val ok = pkg != null && pkg !in app.settings.load().userDenylist
            FrontApp.now.value = FrontApp.Now(pkg, home, bubbleAllowed = ok)
            app.bubbleAnywhere.value = ok
        }
        FrontApp.recheck = see
        see()
    }

    protected fun start(front: String? = VIDEO): MurmurService {
        inFront(front)
        val c = Robolectric.buildService(MurmurService::class.java).create().also { service = it }
        c.get().onStartCommand(Intent(ctx, MurmurService::class.java).setAction(MurmurService.ACTION_SHOW), 0, 1)
        looper.idle()
        return c.get()
    }

    /** No accessibility service runs here, which the service takes for a broken one after a while. */
    protected fun healthy(s: MurmurService) {
        field<BubblePresence>(s, "presence").repair = false
        field<MutableStateFlow<Boolean>>(s, "repair").value = false
        looper.idle()
    }

    protected fun <T> field(o: Any, name: String): T {
        @Suppress("UNCHECKED_CAST")
        return o.javaClass.getDeclaredField(name).apply { isAccessible = true }.get(o) as T
    }

    protected val MurmurService.overlay get() = field<BubbleOverlay>(this, "overlay")
    protected val MurmurService.shown get() = overlay.view.ui.visible
    protected fun MurmurService.state(s: DictationState) {
        ReflectionHelpers.getField<MutableStateFlow<DictationState>>(field<DictationController>(this, "controller"), "_state").value = s
        looper.idle()
    }

    protected fun send(action: String) = service!!.get().onStartCommand(Intent(ctx, MurmurService::class.java).setAction(action), 0, 2).also { looper.idle() }

    protected fun lp(v: View) = v.rootView.layoutParams as WindowManager.LayoutParams

    /** The middle of the bubble or the target, in screen px. */
    protected fun centre(v: View): Pair<Float, Float> = lp(v).let { p -> val r = v.rootView; r.measure(0, 0); p.x + r.measuredWidth / 2f to p.y + r.measuredHeight / 2f }

    /** The line or card beside the bubble; null while none shows. */
    protected fun MurmurService.said(): TextView? {
        val w = field<Any>(overlay, "preview")
        return if (field(w, "shown")) field(w, "text") else null
    }

    /** Everything the service has on screen over a made-up video app, where Android would put it. */
    protected fun shot(s: MurmurService, name: String, dark: Boolean): Bitmap {
        val m = ctx.resources.displayMetrics; val d = m.density
        val bmp = Bitmap.createBitmap(m.widthPixels, m.heightPixels, Bitmap.Config.ARGB_8888)
        val c = Canvas(bmp)
        c.drawColor(if (dark) Color.parseColor("#1a1a1a") else Color.WHITE)
        val p = Paint().apply { color = Color.parseColor("#464544") }
        c.drawRect(0f, 0f, m.widthPixels.toFloat(), 220 * d, p)
        p.color = Color.parseColor(if (dark) "#30302f" else "#deddd7")
        for (i in 0..6) {
            val y = (240 + i * 94) * d
            c.drawRoundRect(16 * d, y, 156 * d, y + 78 * d, 8 * d, 8 * d, p)
            c.drawRoundRect(168 * d, y + 6 * d, m.widthPixels - 16 * d, y + 18 * d, 6 * d, 6 * d, p)
        }
        for (v in listOfNotNull(s.overlay.view.rootView, s.said(), s.overlay.targetView, s.overlay.pickView?.rootView, s.overlay.hideCardView)) {
            val lp = v.layoutParams as WindowManager.LayoutParams
            if (lp.alpha == 0f) continue
            fun spec(n: Int) = if (n > 0) View.MeasureSpec.makeMeasureSpec(n, View.MeasureSpec.EXACTLY) else View.MeasureSpec.UNSPECIFIED
            v.measure(spec(lp.width), spec(lp.height)); v.layout(0, 0, v.measuredWidth, v.measuredHeight)
            val x = (if (lp.gravity and Gravity.RIGHT == Gravity.RIGHT) m.widthPixels - lp.x - v.width else lp.x).toFloat()
            val layer = c.saveLayerAlpha(x, lp.y.toFloat(), x + v.width, (lp.y + v.height).toFloat(), (lp.alpha * 255).toInt())
            c.translate(x, lp.y.toFloat()); v.draw(c)
            c.restoreToCount(layer)
        }
        File("build/reports/screens/ux-bubble").apply { mkdirs() }.resolve("$name.png").outputStream().use { bmp.compress(Bitmap.CompressFormat.PNG, 100, it) }
        return bmp
    }

    protected companion object { const val VIDEO = "com.example.video" }
}
