package com.ayshamusic.newpipe;

import org.junit.jupiter.api.Test;
import org.schabi.newpipe.extractor.MediaFormat;
import org.schabi.newpipe.extractor.services.youtube.ItagItem;
import org.schabi.newpipe.extractor.stream.AudioStream;
import java.util.List;
import static org.junit.jupiter.api.Assertions.*;

class NewPipeAdapterTest {
    private AudioStream stream(String url, MediaFormat format, int bitrate) throws Exception {
        ItagItem item=ItagItem.getItag(140);
        item.setCodec("mp4a.40.2");
        return new AudioStream.Builder().setId("140").setContent(url, true).setMediaFormat(format)
                .setAverageBitrate(bitrate).setItagItem(item).build();
    }
    @Test void selectsOnlySupportedAudioWithoutNetwork() throws Exception {
        AudioStream valid = stream("https://rr1.googlevideo.com/audio?sig=PRIVATE_FIXTURE", MediaFormat.M4A, 128);
        AudioStream badHost = stream("https://googlevideo.com.evil.test/a", MediaFormat.M4A, 256);
        AudioStream wrongFormat = stream("https://rr1.googlevideo.com/a", MediaFormat.WEBMA, 320);
        assertSame(valid, NewPipeAdapter.select(List.of(badHost, wrongFormat, valid)));
        assertThrows(IllegalStateException.class, () -> NewPipeAdapter.select(List.of(badHost, wrongFormat)));
    }
    @Test void pipeRecordIsBoundedToTheLinuxRustContract() throws Exception {
        AudioStream valid=stream("https://rr1.googlevideo.com/videoplayback?sig=PRIVATE_FIXTURE",MediaFormat.M4A,128);
        com.google.gson.JsonObject record=com.google.gson.JsonParser.parseString(Check.record("fixture0001",valid)).getAsJsonObject();
        assertEquals("fixture0001",record.get("id").getAsString());
        assertEquals("none",record.get("vcodec").getAsString());
        assertEquals("mp4a.40.2",record.get("acodec").getAsString());
        assertFalse(record.get("is_live").getAsBoolean());
        assertEquals(1,record.getAsJsonObject("http_headers").size());
        assertThrows(IllegalArgumentException.class,()->Check.record("bad",valid));
        AudioStream badPath=stream("https://rr1.googlevideo.com/other",MediaFormat.M4A,128);
        assertThrows(IllegalStateException.class,()->Check.record("fixture0001",badPath));
    }
    @Test void restrictsUrlsAndNeverMakesRequestForInvalidId() {
        assertTrue(RestrictedDownloader.allowedUrl("https://www.youtube.com/watch?v=fixture0001"));
        for (String url : List.of("http://youtube.com/", "https://youtube.com.evil.test/", "https://user:pw@youtube.com/", "https://127.0.0.1/")) {
            assertFalse(RestrictedDownloader.allowedUrl(url));
        }
        assertThrows(IllegalArgumentException.class, () -> NewPipeAdapter.resolve("invalid"));
    }
}
