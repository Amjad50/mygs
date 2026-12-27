package app.mygs.receiver.tv

import android.content.SharedPreferences
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * How far a new install is through its first open: connect to the games, then in MyGS Launcher ([home]) three settings.
 * The step is kept, so an app closed half way goes on there. Somebody who [used] the app before never sees it.
 */
internal class FirstOpen(private val prefs:SharedPreferences,used:Boolean,private val home:Boolean){
 enum class Step{CONNECT,SETTINGS}
 /** The page that shows; null once through. */
 var step by mutableStateOf(prefs.getString(KEY,null).let{kept->if(kept==null)Step.CONNECT.takeUnless{used} else Step.entries.firstOrNull{it.name==kept&&(it==Step.CONNECT||home)}});private set
 // Kept at once: this start makes the device's key, and with it the next one would count as used.
 init{keep()}
 /** Connected, skipped or done: the next page, or the app. */
 fun next(){step=if(step==Step.CONNECT&&home)Step.SETTINGS else null;keep()}
 private fun keep(){prefs.edit().putString(KEY,step?.name?:"DONE").apply()}
 private companion object{const val KEY="step"}
}
