package app.mygs.receiver

/** Overflow-safe sample-time arithmetic, independent of attachment lifetime. */
object MediaTimes {
 fun framesToNs(frames:Long):Long {require(frames>=0);return Math.addExact(Math.multiplyExact(frames/48000L,1_000_000_000L),(frames%48000L)*1_000_000_000L/48000L)}
}
/** Android's unsigned32-bit playback head wraps; extend it across long sessions. */
class PlaybackHeadCounter {
 private var previous:Long?=null;private var base=0L
 fun reset(){previous=null;base=0}
 fun sample(raw:Int):Long {
  val value=raw.toLong()and 0xffffffffL;val old=previous
  if(old!=null&&value<old){require(old-value>0x80000000L){"Audio playback head regressed"};base=Math.addExact(base,0x100000000L)}
  previous=value;return Math.addExact(base,value)
 }
}
