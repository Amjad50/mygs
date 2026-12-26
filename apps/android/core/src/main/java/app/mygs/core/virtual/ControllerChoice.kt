package app.mygs.core.virtual

import app.mygs.receiver.Capabilities
import app.mygs.receiver.ControllerType

/** BOTH keeps the on-screen layout visible alongside a connected pad. With no pad it behaves like AUTO. */
enum class OnScreen { ON, OFF, AUTO, BOTH }

/**
 * Tracks the preferred controller for the phone UI or a controllers-only join.
 * ON prefers touch, OFF prefers the first physical pad, and AUTO falls back to touch.
 * [drain] tells once that the playing controller changed in a way the host would see.
 * Deviation from the plan: the constructor takes no physicalConnected Boolean; call [physicalConnected] with the pad.
 */
class ControllerChoice(setting: OnScreen, virtual: VirtualController) {
 var setting = setting; private set
 /** The virtual controller that plays whenever one does (active or not). */
 var virtual = virtual; private set
 sealed interface Active {
  data class Physical(val deviceId: Int, val type: ControllerType) : Active
  data class Virtual(val vc: VirtualController) : Active
  data object None : Active
 }

 private class Pad(val type: ControllerType, val caps: Capabilities)
 private val pads = LinkedHashMap<Int, Pad>()
 private var changed = false
 var active: Active = resolve(); private set
 /** The on-screen layout stays visible while a physical pad is preferred. */
 val combined: Boolean get() = setting == OnScreen.BOTH && active is Active.Physical
 val showing: Boolean get() = active is Active.Virtual || combined

 fun physicalConnected(id: Int, type: ControllerType, caps: Capabilities) { pads[id] = Pad(type, caps); update() }
 fun physicalGone(id: Int) { pads.remove(id); update() }
 fun setOnScreen(s: OnScreen) { setting = s; update() }
 fun pick(vc: VirtualController) { virtual = vc; update() }
 fun drain() = changed.also { changed = false }

 private fun resolve(): Active {
  val first = pads.entries.firstOrNull()
  return when {
   setting == OnScreen.ON || (setting != OnScreen.OFF && first == null) -> Active.Virtual(virtual)
   first != null -> Active.Physical(first.key, first.value.type)
   else -> Active.None
  }
 }

 private fun update() {
  val old = active; val new = resolve()
  if (new == old) return
  active = new
  // Another layout the host sees as the same controller (a gyro change, a renamed copy): it plays at once, nothing arrives again.
  if (old is Active.Virtual && new is Active.Virtual && typeOf(old) == typeOf(new) && capsOf(old) == capsOf(new)) return
  changed = true
 }

 /** The controller type [a] arrives as; null for none and for Keyboard & mouse. */
 fun typeOf(a: Active): ControllerType? = when (a) {
  is Active.Physical -> a.type
  is Active.Virtual -> a.vc.kind.type
  Active.None -> null
 }
 fun capsOf(a: Active): Capabilities? = when (a) {
  is Active.Physical -> pads[a.deviceId]?.caps
  is Active.Virtual -> capabilities(a.vc)
  Active.None -> null
 }

 companion object {
  /** What a virtual controller can do for the host; null when it has no controller type (keyboard and mouse). */
  fun capabilities(vc: VirtualController): Capabilities? {
   if (vc.kind.type == null) return null
   if (vc.kind != Kind.PS5) return Capabilities(motion = false, touchpad = false, rumble = true)
   return Capabilities(vc.sendsMotion(), vc.controls.any { it is Control.Touchpad }, rumble = true)
  }
 }
}
