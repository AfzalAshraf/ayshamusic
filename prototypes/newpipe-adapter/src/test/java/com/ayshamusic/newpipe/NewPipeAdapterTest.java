package com.ayshamusic.newpipe;

import org.junit.jupiter.api.Test;
import org.schabi.newpipe.extractor.MediaFormat;
import org.schabi.newpipe.extractor.services.youtube.ItagItem;
import org.schabi.newpipe.extractor.stream.AudioStream;
import java.util.List;
import static org.junit.jupiter.api.Assertions.*;

class NewPipeAdapterTest {
    private AudioStream stream(String url, MediaFormat format, int bitrate) throws Exception {
        return new AudioStream.Builder().setId("140").setContent(url, true).setMediaFormat(format)
                .setAverageBitrate(bitrate).setItagItem(ItagItem.getItag(140)).build();
    }
    @Test void selectsOnlySupportedAudioWithoutNetwork() throws Exception {
        AudioStream valid = stream("https://rr1.googlevideo.com/audio?sig=PRIVATE_FIXTURE", MediaFormat.M4A, 128);
        AudioStream badHost = stream("https://googlevideo.com.evil.test/a", MediaFormat.M4A, 256);
        AudioStream wrongFormat = stream("https://rr1.googlevideo.com/a", MediaFormat.WEBMA, 320);
        assertSame(valid, NewPipeAdapter.select(List.of(badHost, wrongFormat, valid)));
        assertThrows(IllegalStateException.class, () -> NewPipeAdapter.select(List.of(badHost, wrongFormat)));
    }
    @Test void restrictsUrlsAndNeverMakesRequestForInvalidId() {
        assertTrue(RestrictedDownloader.allowedUrl("https://www.youtube.com/watch?v=fixture0001"));
        for (String url : List.of("http://youtube.com/", "https://youtube.com.evil.test/", "https://user:pw@youtube.com/", "https://127.0.0.1/")) {
            assertFalse(RestrictedDownloader.allowedUrl(url));
        }
        assertThrows(IllegalArgumentException.class, () -> NewPipeAdapter.resolve("invalid"));
    }
}
