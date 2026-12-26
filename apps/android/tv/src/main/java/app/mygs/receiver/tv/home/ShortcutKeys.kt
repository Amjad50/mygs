package app.mygs.receiver.tv

import android.view.KeyEvent.*
import app.mygs.receiver.PadBit

internal const val SELECT_HOLD_MS=600L

/** Some controllers send Android's Menu key for Start. Leave the remote's Menu key alone. */
internal fun shortcutMenuKey(bit:Int)=if(bit==PadBit.START)KEYCODE_BUTTON_START else KEYCODE_MENU

/** A Select tap was held back on its down; Compose drops an up whose down it never saw, so replay both. */
internal fun <E> tapReplay(up:E,withAction:(E,Int)->E)=listOf(withAction(up,ACTION_DOWN),withAction(up,ACTION_UP))

internal enum class ShortcutAction{PASS,CONSUME,OPEN,CLOSE,ARM_SELECT,TAP_SELECT,ARM_MENU,ANDROID}

/**
 * Menu belongs to the overlay. A Select press belongs to either its hold or its tap, once; so does a Menu press where
 * [menuHolds]: tapped it opens Shortcuts as it is released, held it opens Android's settings.
 */
internal class ShortcutKeys(private val menuHolds:Boolean=false){
 private data class Press(val started:Long,var spent:Boolean=false)
 private val select=mutableMapOf<Int,Press>()
 private var menu:Press?=null

 fun key(code:Int,down:Boolean,repeat:Int,canceled:Boolean,device:Int,started:Long,open:Boolean,available:Boolean,
  heldMs:Long=0):ShortcutAction{
  if(code==KEYCODE_BUTTON_SELECT){
   if(down&&repeat==0&&available&&!open){
    select[device]=Press(started)
    return ShortcutAction.ARM_SELECT
   }
   val press=select[device]
   if(press?.started==started){
    if(down)return ShortcutAction.CONSUME
    select.remove(device)
    if(press.spent||canceled||!available||open)return ShortcutAction.CONSUME
    return if(heldMs>=SELECT_HOLD_MS)ShortcutAction.OPEN else ShortcutAction.TAP_SELECT
   }
  }
  if(!available)return ShortcutAction.PASS
  return when(code){
   KEYCODE_MENU->when{
    down&&repeat==0&&!canceled->{
     menu=Press(started).takeIf{menuHolds&&!open}
     if(open)ShortcutAction.CLOSE else if(menuHolds)ShortcutAction.ARM_MENU else ShortcutAction.OPEN
    }
    down->ShortcutAction.CONSUME
    else->{
     val press=menu?.takeIf{it.started==started&&!it.spent};menu=null
     if(press==null||canceled||open)ShortcutAction.CONSUME else if(heldMs>=SELECT_HOLD_MS)ShortcutAction.ANDROID else ShortcutAction.OPEN
    }
   }
   KEYCODE_BUTTON_B,KEYCODE_BACK,KEYCODE_ESCAPE->
    if(!open)ShortcutAction.PASS else if(!down&&!canceled)ShortcutAction.CLOSE else ShortcutAction.CONSUME
   KEYCODE_BUTTON_SELECT->ShortcutAction.CONSUME
   else->ShortcutAction.PASS
  }
 }

 fun selectHeld(device:Int,started:Long,open:Boolean,available:Boolean):ShortcutAction{
  val press=select[device]?.takeIf{it.started==started&&!it.spent}?:return ShortcutAction.CONSUME
  press.spent=true
  return if(available&&!open)ShortcutAction.OPEN else ShortcutAction.CONSUME
 }

 fun menuHeld(started:Long,available:Boolean):ShortcutAction{
  val press=menu?.takeIf{it.started==started&&!it.spent}?:return ShortcutAction.CONSUME
  press.spent=true
  return if(available)ShortcutAction.ANDROID else ShortcutAction.CONSUME
 }

 fun cancelSelect(device:Int?=null){
  menu?.spent=true
  if(device==null)select.values.forEach{it.spent=true} else select.remove(device)
 }
}
