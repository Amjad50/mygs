package app.mygs.ui

import android.content.Context
import android.net.ConnectivityManager
import android.net.NetworkCapabilities
import android.net.wifi.WifiManager
import app.mygs.core.group.GroupController

/** This device's network for the play panel's Info: Wi-Fi or Ethernet, nothing on mobile data. */
fun linkOf(ctx:Context)=runCatching{ctx.getSystemService(ConnectivityManager::class.java)?.let{it.getNetworkCapabilities(it.activeNetwork)}}.getOrNull()?.let{
 when{it.hasTransport(NetworkCapabilities.TRANSPORT_WIFI)->"Wi-Fi";it.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)->"Ethernet";else->null}
}

/** The multicast locks of an app: while its [group] listens in front, and while one search runs. Android lists them under [tag]. */
class MulticastLocks(private val context:Context,private val tag:String,private val group:()->GroupController){
 private var held:WifiManager.MulticastLock?=null
 private fun take(name:String)=runCatching{context.applicationContext.getSystemService(WifiManager::class.java)?.createMulticastLock(name)?.apply{setReferenceCounted(false);acquire()}}.getOrNull()
 private fun drop(lock:WifiManager.MulticastLock?){runCatching{if(lock?.isHeld==true)lock.release()}}
 /** The group listens and announces while this device is in front and plays nothing. */
 fun groupForeground(){if(held==null)held=take("$tag-group");group().onForeground()}
 fun groupBackground(){group().onBackground();drop(held);held=null}
 fun during(block:()->Unit){val lock=take(tag);try{block()}finally{drop(lock)}}
}
