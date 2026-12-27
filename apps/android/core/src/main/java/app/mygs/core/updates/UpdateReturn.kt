package app.mygs.core.updates

import android.annotation.SuppressLint
import android.content.Context
import android.content.SharedPreferences

/**
 * Whether the app was in front as Android replaced it. Android ends the old version without a word, so it notes the time again and
 * again while an install is under way and it is in front; the new version reads how old the last note is. Times are since the TV's
 * start, in ms.
 */
class UpdateReturn(private val prefs:SharedPreferences){
 constructor(context:Context):this(context.getSharedPreferences("updates",Context.MODE_PRIVATE))
 /** Written at once: the process can end with the next step. */
 @SuppressLint("ApplySharedPref") internal fun inFront(now:Long){prefs.edit().putLong(KEY,now).commit()}
 /** The person left, or there is no install any more. */
 @SuppressLint("ApplySharedPref") internal fun left(){if(prefs.contains(KEY))prefs.edit().remove(KEY).commit()}
 /** For the new version, once: the old one was in front until the end, just now. */
 fun take(now:Long)=(now-prefs.getLong(KEY,Long.MIN_VALUE/2) in 0..FRESH_MS).also{left()}
 internal companion object{
  private const val KEY="inFront"
  const val NOTE_MS=1000L
  /** Android may still be preparing the new version after it ended the old one; past this the person does something else. */
  const val FRESH_MS=60*1000L
 }
}
