package app.mygs.receiver.tv

import android.content.SharedPreferences
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue

/**
 * How far a new install is through its first open: a welcome, connect to the games, then in MyGS Launcher ([home]) four settings.
 * The step is kept, so an app closed half way goes on there. Somebody who [used] the app before never sees it.
 */
internal class FirstOpen(private val prefs:SharedPreferences,used:Boolean,val home:Boolean){
 enum class Step{WELCOME,CONNECT,SETTINGS}
 /** The page that shows; null once through. */
 var step by mutableStateOf(prefs.getString(KEY,null).let{kept->if(kept==null)Step.WELCOME.takeUnless{used} else Step.entries.firstOrNull{it.name==kept&&(it!=Step.SETTINGS||home)}});private set
 // Kept at once: this start makes the device's key, and with it the next one would count as used.
 init{keep()}
 /** Read, connected, skipped or done: the next page, or the app. */
 fun next(){step=when(step){Step.WELCOME->Step.CONNECT;Step.CONNECT->Step.SETTINGS.takeIf{home};else->null};keep()}
 /** One page back. False on the welcome, which has none before it: the app's own Back decides. The settings are left as by Done. */
 fun back():Boolean{when(step){Step.CONNECT->{step=Step.WELCOME;keep()};Step.SETTINGS->next();else->return false};return true}
 private fun keep(){prefs.edit().putString(KEY,step?.name?:"DONE").apply()}
 private companion object{const val KEY="step"}
}
