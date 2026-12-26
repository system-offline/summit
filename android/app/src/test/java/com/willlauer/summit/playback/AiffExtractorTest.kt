package com.willlauer.summit.playback

import androidx.annotation.OptIn
import androidx.media3.common.C
import androidx.media3.common.DataReader
import androidx.media3.common.Format
import androidx.media3.common.util.ParsableByteArray
import androidx.media3.common.util.UnstableApi
import androidx.media3.extractor.*
import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayOutputStream
import java.io.DataOutputStream
import java.io.IOException

@OptIn(UnstableApi::class)
class AiffExtractorTest {
    private val rate = 8000
    private val pcm = ByteArray(rate * 2 * 3) { (it * 31 + it / 256).toByte() }  // 3 s, 16-bit mono
    private val file = ByteArrayOutputStream().also { o ->
        val d = DataOutputStream(o)
        d.writeBytes("FORM"); d.writeInt(4 + 26 + 16 + pcm.size); d.writeBytes("AIFF")
        d.writeBytes("COMM"); d.writeInt(18); d.writeShort(1); d.writeInt(pcm.size / 2); d.writeShort(16)
        d.writeShort(16383 + 12); d.writeLong(rate.toLong() shl (63 - 12))  // 8000 as an 80-bit float
        d.writeBytes("SSND"); d.writeInt(pcm.size + 8); d.writeInt(0); d.writeInt(0); d.write(pcm)
    }.toByteArray()

    /** Hands the file out in odd-sized pieces, and fails once at [failAt]: part-way through a sample buffer. */
    private inner class Reader(var pos: Int, val failAt: Int) : DataReader {
        override fun read(b: ByteArray, off: Int, len: Int): Int {
            if (pos >= file.size) return C.RESULT_END_OF_INPUT
            if (!failed && pos >= failAt) { failed = true; throw IOException("card hiccup") }
            val n = minOf(len, 333, file.size - pos); System.arraycopy(file, pos, b, off, n); pos += n; return n
        }
    }
    private var failed = false

    @Test fun aReadErrorThatRecoversPlaysOn() {  // L48
        val out = ByteArrayOutputStream()
        val track = object : TrackOutput {
            override fun format(format: Format) {}
            override fun sampleData(input: DataReader, length: Int, allowEndOfInput: Boolean, sampleDataPart: Int) = throw AssertionError()
            override fun sampleData(data: ParsableByteArray, length: Int, sampleDataPart: Int) { out.write(data.data, data.position, length) }
            override fun sampleMetadata(timeUs: Long, flags: Int, size: Int, offset: Int, cryptoData: TrackOutput.CryptoData?) {}
        }
        val x = AiffExtractor()
        x.init(object : ExtractorOutput {
            override fun track(id: Int, type: Int) = track
            override fun endTracks() {}
            override fun seekMap(seekMap: SeekMap) {}
        })
        // as Media3's loader does: after an error, open again where the input had got to; after a seek, where it says
        val at = PositionHolder(); var pos = 0L; var res = Extractor.RESULT_CONTINUE; var tries = 0
        while (res != Extractor.RESULT_END_OF_INPUT) {
            assertTrue(tries++ < 50)
            val input = DefaultExtractorInput(Reader(pos.toInt(), failAt = file.size / 2 + 700), pos, file.size.toLong())
            res = Extractor.RESULT_CONTINUE
            try { while (res == Extractor.RESULT_CONTINUE) res = x.read(input, at) } catch (e: IOException) { res = Extractor.RESULT_CONTINUE }
            pos = if (res == Extractor.RESULT_SEEK) at.position else input.position
        }
        assertTrue(failed)
        val want = ByteArray(pcm.size) { pcm[it xor 1] }  // little-endian
        assertArrayEquals(want, out.toByteArray())
    }
}
