package app.mygs.receiver
import org.junit.Assert.*
import org.junit.Test
class MediaTimesTest {
 @Test fun framesBeyondOneDayDoNotWrap(){assertEquals(300_000_000_000_000L,MediaTimes.framesToNs(14_400_000_000L))}
 @Test fun playbackHeadExtendsAcrossUnsignedWrap(){val h=PlaybackHeadCounter();assertEquals(4_294_967_200L,h.sample(-96));assertEquals(4_294_967_346L,h.sample(50));h.reset();assertEquals(0L,h.sample(0))}
}
