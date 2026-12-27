package com.ayshamusic.newpipe;

import org.schabi.newpipe.extractor.MediaFormat;
import org.schabi.newpipe.extractor.NewPipe;
import org.schabi.newpipe.extractor.ServiceList;
import org.schabi.newpipe.extractor.stream.AudioStream;
import org.schabi.newpipe.extractor.stream.DeliveryMethod;
import org.schabi.newpipe.extractor.stream.StreamExtractor;
import org.schabi.newpipe.extractor.stream.StreamType;
import java.net.URI;
import java.util.Comparator;
import java.util.List;
import java.util.regex.Pattern;

/** Prototype only: not yet called by Aysha playback or its Android APK. */
public final class NewPipeAdapter {
    private static final Pattern VIDEO_ID = Pattern.compile("[A-Za-z0-9_-]{11}");
    private NewPipeAdapter() {}

    public static AudioStream resolve(String id) throws Exception {
        if (id == null || !VIDEO_ID.matcher(id).matches()) throw new IllegalArgumentException("invalid_video_id");
        NewPipe.init(new RestrictedDownloader());
        StreamExtractor extractor = ServiceList.YouTube.getStreamExtractor("https://www.youtube.com/watch?v=" + id);
        extractor.fetchPage();
        StreamType type = extractor.getStreamType();
        if (type != StreamType.VIDEO_STREAM && type != StreamType.AUDIO_STREAM) {
            throw new IllegalStateException("live_stream_unsupported");
        }
        return select(extractor.getAudioStreams());
    }

    static AudioStream select(List<AudioStream> streams) {
        return streams.stream().filter(s -> s != null && s.isUrl()
                && s.getFormat() == MediaFormat.M4A
                && s.getDeliveryMethod() == DeliveryMethod.PROGRESSIVE_HTTP
                && s.getItag() > 0 && s.getAverageBitrate() > 0
                && isAllowedMediaUrl(s.getContent()))
            .max(Comparator.comparingInt(AudioStream::getAverageBitrate))
            .orElseThrow(() -> new IllegalStateException("no_supported_audio"));
    }

    static boolean isAllowedMediaUrl(String text) {
        if (text == null || text.length() > 8192) return false;
        try {
            URI url = URI.create(text);
            String host = url.getHost();
            return "https".equalsIgnoreCase(url.getScheme()) && url.getUserInfo() == null
                    && (url.getPort() == -1 || url.getPort() == 443) && host != null
                    && (host.equalsIgnoreCase("googlevideo.com") || host.toLowerCase(java.util.Locale.ROOT).endsWith(".googlevideo.com"));
        } catch (IllegalArgumentException ignored) { return false; }
    }
}
