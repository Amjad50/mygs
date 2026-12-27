package app.mygs.receiver.tv

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.os.SystemClock
import app.mygs.core.updates.UpdateReturn

/**
 * MyGS Launcher updated itself: Android ended it and shows whatever app was open before. Its new version comes back to the front
 * when the person was in it until then and it is the Home app, the only kind Android lets do so (from Android 12).
 */
class BackAfterUpdate:BroadcastReceiver(){
 override fun onReceive(context:Context,intent:Intent){
  if(intent.action!=Intent.ACTION_MY_PACKAGE_REPLACED||!UpdateReturn(context).take(SystemClock.elapsedRealtime()))return
  // Without a component, as the Home button's: named, it would open a second copy beside the TV's home screen.
  val home=Intent(Intent.ACTION_MAIN).addCategory(Intent.CATEGORY_HOME)
  val chosen=context.packageManager.resolveActivity(home,PackageManager.MATCH_DEFAULT_ONLY)?.activityInfo?.packageName
  if(chosen!=context.packageName)return
  context.startActivity(home.setPackage(context.packageName).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
 }
}
