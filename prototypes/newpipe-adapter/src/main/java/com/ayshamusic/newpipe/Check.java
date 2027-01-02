package com.ayshamusic.newpipe;

import com.google.gson.JsonObject;
import org.schabi.newpipe.extractor.stream.AudioStream;
import java.net.URI;

/** Linux CLI. --pipe is internal IPC: stdout contains a sensitive stream URL. */
public final class Check {
    static String record(String id, AudioStream stream) {
        if (id == null || !id.matches("[A-Za-z0-9_-]{11}")) throw new IllegalArgumentException("invalid_video_id");
        String codec = stream.getCodec();
        if (!("mp4a.40.2".equals(codec) || "mp4a.40.5".equals(codec))) {
            throw new IllegalStateException("unsupported_codec");
        }
        URI uri = URI.create(stream.getContent());
        if (!NewPipeAdapter.isAllowedMediaUrl(uri.toString()) || !"/videoplayback".equals(uri.getPath()) || uri.getFragment() != null) {
            throw new IllegalStateException("unsupported_url");
        }
        JsonObject headers = new JsonObject();
        headers.addProperty("User-Agent", RestrictedDownloader.USER_AGENT);
        JsonObject object = new JsonObject();
        object.addProperty("id", id);
        object.addProperty("url", uri.toASCIIString());
        object.add("http_headers", headers);
        object.addProperty("protocol", "https");
        object.addProperty("vcodec", "none");
        object.addProperty("acodec", codec);
        object.addProperty("ext", "m4a");
        object.addProperty("is_live", false);
        object.addProperty("live_status", "not_live");
        return object.toString();
    }

    public static void main(String[] args) {
        if (args.length == 1 && "--offline-fixture".equals(args[0])) {
            try {
                org.schabi.newpipe.extractor.services.youtube.ItagItem item = org.schabi.newpipe.extractor.services.youtube.ItagItem.getItag(140);
                item.setCodec("mp4a.40.2");
                AudioStream fixture = new AudioStream.Builder().setId("140")
                        .setContent("https://rr1.googlevideo.com/videoplayback?sig=OFFLINE_FIXTURE", true)
                        .setMediaFormat(org.schabi.newpipe.extractor.MediaFormat.M4A)
                        .setAverageBitrate(128).setItagItem(item).build();
                System.out.print(record("fixture0001", fixture));
            } catch (Exception e) { System.err.println("offline_fixture_failed"); System.exit(1); }
            return;
        }
        if (args.length != 2 || !("--video-id".equals(args[0]) || "--pipe".equals(args[0]))
                || !args[1].matches("[A-Za-z0-9_-]{11}")) {
            System.err.println("Usage: --video-id VIDEO_ID (makes a live provider request)");
            System.exit(2); return;
        }
        try {
            AudioStream stream = NewPipeAdapter.resolve(args[1]);
            if ("--pipe".equals(args[0])) System.out.print(record(args[1], stream));
            else System.out.println("NewPipe returned a supported audio stream. Playback is not tested.");
        } catch (Exception e) {
            System.err.println("NewPipe could not obtain a supported audio stream. Playback is not tested.");
            System.exit(1);
        }
    }
}
