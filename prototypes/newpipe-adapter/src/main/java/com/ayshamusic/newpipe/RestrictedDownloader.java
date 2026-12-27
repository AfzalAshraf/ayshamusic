package com.ayshamusic.newpipe;

import org.schabi.newpipe.extractor.downloader.Downloader;
import org.schabi.newpipe.extractor.downloader.Request;
import org.schabi.newpipe.extractor.downloader.Response;
import org.schabi.newpipe.extractor.exceptions.ReCaptchaException;
import java.io.IOException;
import java.io.InputStream;
import java.net.URI;
import java.net.http.HttpClient;
import java.net.http.HttpRequest;
import java.net.http.HttpResponse;
import java.nio.charset.StandardCharsets;
import java.time.Duration;
import java.util.Locale;
import java.util.Set;

/** Linux prototype transport, not an Android transport. No cookies or redirects. */
final class RestrictedDownloader extends Downloader {
    static final String USER_AGENT = "AyshaMusic-NewPipe/1.0";
    private static final int LIMIT = 2 * 1024 * 1024;
    private static final Set<String> HEADERS = Set.of("accept", "accept-language", "content-type", "origin", "referer", "user-agent", "x-youtube-client-name", "x-youtube-client-version", "x-goog-visitor-id");
    private final HttpClient client = HttpClient.newBuilder().followRedirects(HttpClient.Redirect.NEVER)
            .connectTimeout(Duration.ofSeconds(8)).build();

    static boolean allowedUrl(String raw) {
        if (raw == null || raw.length() > 8192) return false;
        try {
            URI uri = URI.create(raw); String host = uri.getHost();
            if (!"https".equalsIgnoreCase(uri.getScheme()) || uri.getUserInfo() != null
                    || (uri.getPort() != -1 && uri.getPort() != 443) || host == null) return false;
            host = host.toLowerCase(Locale.ROOT);
            return allowedHost(host, "youtube.com") || allowedHost(host, "youtubei.googleapis.com")
                    || allowedHost(host, "googlevideo.com") || allowedHost(host, "ytimg.com");
        } catch (IllegalArgumentException ignored) { return false; }
    }
    private static boolean allowedHost(String host, String domain) {return host.equals(domain) || host.endsWith("." + domain);}

    @Override public Response execute(Request request) throws IOException, ReCaptchaException {
        if (!allowedUrl(request.url())) throw new IOException("metadata_url_rejected");
        if (!Set.of("GET", "POST", "HEAD").contains(request.httpMethod())) throw new IOException("metadata_method_rejected");
        byte[] data = request.dataToSend();
        if (data != null && data.length > LIMIT) throw new IOException("metadata_request_too_large");
        try {
            HttpRequest.Builder builder = HttpRequest.newBuilder(URI.create(request.url())).timeout(Duration.ofSeconds(15));
            if (request.headers().keySet().stream().noneMatch(name -> name.equalsIgnoreCase("user-agent"))) {
                builder.header("User-Agent", USER_AGENT);
            }
            request.headers().forEach((name, values) -> {
                if (HEADERS.contains(name.toLowerCase(Locale.ROOT))) for (String value : values) {
                    if (value.length() <= 2048 && value.chars().allMatch(c -> c >= 32 && c < 127)) builder.header(name, value);
                }
            });
            builder.method(request.httpMethod(), data == null ? HttpRequest.BodyPublishers.noBody() : HttpRequest.BodyPublishers.ofByteArray(data));
            HttpResponse<InputStream> response = client.send(builder.build(), HttpResponse.BodyHandlers.ofInputStream());
            try (InputStream body = response.body()) {
                if (response.statusCode() == 429) throw new ReCaptchaException("provider_challenge", "");
                byte[] bytes = body.readNBytes(LIMIT + 1);
                if (bytes.length > LIMIT) throw new IOException("metadata_response_too_large");
                return new Response(response.statusCode(), "", response.headers().map(), new String(bytes, StandardCharsets.UTF_8), request.url());
            }
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt(); throw new IOException("metadata_interrupted");
        } catch (IllegalArgumentException e) { throw new IOException("metadata_request_invalid"); }
    }
}
