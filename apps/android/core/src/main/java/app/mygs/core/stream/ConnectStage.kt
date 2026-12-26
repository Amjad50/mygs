package app.mygs.core.stream

/** The steps of starting a stream, in order; a failure names the step it stopped at and a hint. */
enum class ConnectStage(val label:String,val hint:String) {
 REACH_HOST("Reach host","check the host is on and on the same network"),
 HANDSHAKE("QUIC handshake","check the port and firewall on the host"),
 LAUNCH("Launch","the host could not start the game"),
 UDP_MEDIA("UDP media path","a firewall may block UDP, the slower path is used if it can"),
 FIRST_FRAME("First frame","the host or the decoder sent no picture");

 /** One line for a failure at this step. */
 fun failure():String="$label failed: $hint"

 companion object {
  /** Where a start is: [replied] the host answered, [launched] the game runs, [attached] the stream is attached, [video] a video packet came. */
  fun at(replied:Boolean,launched:Boolean,attached:Boolean,video:Boolean):ConnectStage=when {
   !replied->HANDSHAKE
   !launched||!attached->LAUNCH
   !video->UDP_MEDIA
   else->FIRST_FRAME
  }
 }
}
