package com.ayshamusic.newpipe;

/** Explicit opt-in Linux diagnostic. Never prints stream URLs or exception details. */
public final class Check {
    public static void main(String[] args) {
        if (args.length != 2 || !"--video-id".equals(args[0]) || !args[1].matches("[A-Za-z0-9_-]{11}")) {
            System.err.println("Usage: --video-id VIDEO_ID (makes a live provider request)");
            System.exit(2); return;
        }
        try {
            NewPipeAdapter.resolve(args[1]);
            System.out.println("NewPipe returned a supported audio stream. Playback is not tested.");
        } catch (Exception e) {
            System.err.println("NewPipe could not obtain a supported audio stream. Playback is not tested.");
            System.exit(1);
        }
    }
}
