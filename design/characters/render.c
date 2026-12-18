// Renders the Genesis X characters: soft clay figures, ray-marched from signed distance
// fields. No dependencies.
//
//   cc -O3 -ffast-math -fopenmp design/characters/render.c -o target/characters/render -lm
//   target/characters/render <character> <open|blink> <size> [own|RRGGBB] > out.pam
//
// Without a colour the picture is a paint map, which the apps turn into a character of any
// colour. With c a channel of the body colour and k that of the eyes (all 0 to 1, sRGB):
//
//   channel = 1.25 * c * R + G + k * B
//
// R is the light on the clay, G its highlights and the glint, B the eyes and the smile.
// k is dark, or light on a dark body (see ink_for). See render.sh for the whole set.
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

typedef struct { float x, y, z; } V;
static V v(float x, float y, float z) { return (V){x, y, z}; }
static V add(V a, V b) { return v(a.x + b.x, a.y + b.y, a.z + b.z); }
static V sub(V a, V b) { return v(a.x - b.x, a.y - b.y, a.z - b.z); }
static V mul(V a, float s) { return v(a.x * s, a.y * s, a.z * s); }
static float dot(V a, V b) { return a.x * b.x + a.y * b.y + a.z * b.z; }
static float len(V a) { return sqrtf(dot(a, a)); }
static V norm(V a) { return mul(a, 1 / len(a)); }
static float clampf(float x, float a, float b) { return x < a ? a : x > b ? b : x; }
static float mixf(float a, float b, float t) { return a + (b - a) * t; }
static float sstep(float a, float b, float x) { x = clampf((x - a) / (b - a), 0, 1); return x * x * (3 - 2 * x); }
static float smin(float a, float b, float k) { float h = fmaxf(k - fabsf(a - b), 0) / k; return fminf(a, b) - h * h * h * k / 6; }
static V rotz(V p, float a) { float c = cosf(a), s = sinf(a); return v(c * p.x - s * p.y, s * p.x + c * p.y, p.z); }
static V roty(V p, float a) { float c = cosf(a), s = sinf(a); return v(c * p.x + s * p.z, p.y, -s * p.x + c * p.z); }

static const float GAIN = 1.25f;
static float srgb(float x) { x = clampf(x, 0, 1); return x <= .0031308f ? 12.92f * x : 1.055f * powf(x, 1 / 2.4f) - .055f; }
static float linear(float x) { return x <= .04045f ? x / 12.92f : powf((x + .055f) / 1.055f, 2.4f); }
// Keeps bright colours from clipping to white.
static float tone(float x) { return x < .75f ? x : .75f + .25f * (1 - expf(-(x - .75f) / .25f)); }
static V hex(unsigned h) {
  return v(((h >> 16) & 255) / 255.f, ((h >> 8) & 255) / 255.f, (h & 255) / 255.f);
}
// The eyes of a body of this colour. The apps have the same rule.
static V ink_for(V c) {
  return .2126f * linear(c.x) + .7152f * linear(c.y) + .0722f * linear(c.z) < .05f ? hex(0xF4EFE8) : hex(0x17131A);
}

static float sphere(V p, V c, float r) { return len(sub(p, c)) - r; }
static float ellipsoid(V p, V c, V r) {
  p = sub(p, c);
  float k0 = len(v(p.x / r.x, p.y / r.y, p.z / r.z)), k1 = len(v(p.x / (r.x * r.x), p.y / (r.y * r.y), p.z / (r.z * r.z)));
  return k1 < 1e-6f ? -fminf(r.x, fminf(r.y, r.z)) : k0 * (k0 - 1) / k1;
}
static float sgn(float x) { return x > 0 ? 1 : x < 0 ? -1 : 0; }
// The hull of a sphere of r1 at a and one of r2 at b (Inigo Quilez's round cone).
static float cone(V p, V a, V b, float r1, float r2) {
  V ba = sub(b, a), pa = sub(p, a);
  float l2 = dot(ba, ba), rr = r1 - r2, a2 = l2 - rr * rr, il2 = 1 / l2;
  float y = dot(pa, ba), z = y - l2;
  V w = sub(mul(pa, l2), mul(ba, y));
  float x2 = dot(w, w), y2 = y * y * l2, z2 = z * z * l2, k = sgn(rr) * rr * rr * x2;
  if (sgn(z) * a2 * z2 > k) return sqrtf(x2 + z2) * il2 - r2;
  if (sgn(y) * a2 * y2 < k) return sqrtf(x2 + y2) * il2 - r1;
  return (sqrtf(x2 * a2 * il2) + y * rr) * il2 - r1;
}

// One plain lump each, with two eyes and a smile: no limbs, ears or things worn.
enum { EXI, NOVA, PUFF, DEW, TOFU, MOCHI, BOO, BEAN, COUNT };
static const char *NAMES[] = {"exi", "nova", "puff", "dew", "tofu", "mochi", "boo", "bean"};

typedef struct {
  unsigned body;
  float eye_x, eye_y;      // eye centres: ±eye_x
  float yaw, roll;
  float scale, cy;         // framing
} Look;

static const float EYE_W = .098f, EYE_H = .148f;

static const Look LOOKS[] = {
  [EXI]   = {0xF5402C, .215f,  .08f, -.20f,  .05f, 1.00f,  .00f},
  [NOVA]  = {0xFFC21A, .215f,  .03f,  .18f, -.08f, 1.02f,  .05f},
  [PUFF]  = {0xAFCBFF, .230f, -.10f, -.18f,  .00f, 1.02f, -.02f},
  [DEW]   = {0x16B8D8, .230f, -.22f,  .18f,  .05f, 1.06f, -.03f},
  [TOFU]  = {0xF1DFC0, .235f,  .04f, -.18f,  .04f, 1.06f,  .00f},
  [MOCHI] = {0xFF8DB4, .240f, -.06f,  .18f, -.03f, 1.02f, -.04f},
  [BOO]   = {0x9A7BFF, .225f,  .20f, -.20f, -.04f, 1.06f,  .02f},
  [BEAN]  = {0x2FBF8F, .205f,  .20f, -.10f, -.16f, 1.02f,  .00f},
};

// Distance to the figure.
static float map(int c, V p) {
  switch (c) {
    case EXI: {
      // The mark of Genesis X as a puffy letter: two straight, fat bars.
      const float r = .35f;
      float d = 1e9f;
      for (int i = 0; i < 2; i++) {
        V w = rotz(p, i ? .80f : -.80f);
        V b = v(fabsf(w.x) - 1.08f + r, fabsf(w.y) - .36f + r, fabsf(w.z) - .40f + r);
        float in = fminf(fmaxf(b.x, fmaxf(b.y, b.z)), 0);
        d = smin(d, len(v(fmaxf(b.x, 0), fmaxf(b.y, 0), fmaxf(b.z, 0))) + in - r, .14f);
      }
      return d;
    }
    case NOVA: {
      float d = ellipsoid(p, v(0, 0, 0), v(.62f, .60f, .52f));
      for (int i = 0; i < 5; i++) {
        float an = (float)M_PI / 2 + i * 2 * (float)M_PI / 5;
        d = smin(d, cone(p, v(0, 0, 0), v(.72f * cosf(an), .72f * sinf(an), 0), .48f, .24f), .30f);
      }
      return d;
    }
    case PUFF: {
      float d = cone(p, v(-.50f, -.24f, 0), v(.52f, -.24f, 0), .44f, .42f);
      return smin(d, sphere(p, v(0, .14f, 0), .58f), .16f);
    }
    case DEW:
      return smin(sphere(p, v(0, -.22f, 0), .74f), cone(p, v(0, -.02f, 0), v(0, .76f, 0), .58f, .13f), .20f);
    case TOFU: {
      const float r = .40f;
      V q = v(fabsf(p.x) - .76f + r, fabsf(p.y) - .72f + r, fabsf(p.z) - .60f + r);
      float in = fminf(fmaxf(q.x, fmaxf(q.y, q.z)), 0);
      return len(v(fmaxf(q.x, 0), fmaxf(q.y, 0), fmaxf(q.z, 0))) + in - r;
    }
    case MOCHI:
      // A rice cake, settled on its base.
      return -smin(-ellipsoid(p, v(0, -.10f, 0), v(.94f, .72f, .74f)), p.y + .62f, .34f);
    case BOO: {
      // A sheet over nothing: a capsule with a softly waved hem.
      float d = len(v(p.x, p.y - clampf(p.y, -1.2f, .20f), p.z)) - .74f;
      return -smin(-d, p.y + .74f + .05f * cosf(p.x * 12.6f), .20f) * .75f;
    }
    case BEAN:
      return smin(cone(p, v(-.07f, .36f, 0), v(.07f, 0, 0), .56f, .56f), cone(p, v(.07f, 0, 0), v(-.07f, -.36f, 0), .56f, .58f), .20f);
  }
  return 1e9f;
}

static V normal(int c, V p) {
  const float e = .0015f;
  V k1 = v(1, -1, -1), k2 = v(-1, -1, 1), k3 = v(-1, 1, -1), k4 = v(1, 1, 1);
  V n = add(add(mul(k1, map(c, add(p, mul(k1, e)))), mul(k2, map(c, add(p, mul(k2, e))))),
            add(mul(k3, map(c, add(p, mul(k3, e)))), mul(k4, map(c, add(p, mul(k4, e))))));
  return norm(n);
}

static float shadow(int c, V p, V l) {
  float res = 1, t = .04f;
  for (int i = 0; i < 40 && t < 2.2f; i++) {
    float h = map(c, add(p, mul(l, t)));
    res = fminf(res, 5 * h / t);
    if (res < .01f) return 0;
    t += clampf(h, .02f, .15f);
  }
  return clampf(res, 0, 1);
}

static float occlusion(int c, V p, V n) {
  float o = 0, s = 1;
  for (int i = 1; i <= 5; i++) {
    float h = .05f * i;
    o += (h - map(c, add(p, mul(n, h)))) * s;
    s *= .8f;
  }
  return clampf(1 - 1.5f * o, 0, 1);
}

// The face is painted on, seen from the front. Returns how much of each paint covers p.
typedef struct { float ink, shine; } Face;
static Face face(const Look *k, V p, V n, int blink) {
  Face f = {0, 0};
  if (n.z < .05f || p.z < 0) return f;
  const float aa = .006f;
  float x = p.x, y = p.y - k->eye_y, ax = fabsf(x) - k->eye_x;
  if (!blink) {
    f.ink = 1 - sstep(1 - aa * 8, 1 + aa * 8, hypotf(ax / EYE_W, y / EYE_H));
    // Both eyes catch the same light.
    float sx = x > 0 ? x - k->eye_x : x + k->eye_x;
    f.shine = 1 - sstep(.86f, 1.14f, hypotf((sx + EYE_W * .26f) / (EYE_W * .38f), (y - EYE_H * .42f) / (EYE_H * .28f)));
  } else {
    // Closed: a happy upward arc.
    float r = EYE_W * 1.08f, d = fabsf(hypotf(ax, y + r * .45f) - r);
    float ang = atan2f(y + r * .45f, ax), w = .027f;
    if (ang < .35f || ang > (float)M_PI - .35f) {
      float ca = r * cosf(.35f), sa = r * sinf(.35f) - r * .45f;
      d = hypotf(fabsf(ax) - ca, y - sa);
    }
    f.ink = 1 - sstep(w - aa, w + aa, d);
  }
  // A small smile between the eyes.
  float my = y + EYE_H * .62f, r = .062f, ang = atan2f(-my, x), d = fabsf(hypotf(x, my) - r), lim = .30f;
  if (ang < lim || ang > (float)M_PI - lim) d = hypotf(fabsf(x) - r * cosf(lim), my + r * sinf(lim));
  f.ink = fmaxf(f.ink, 1 - sstep(.0195f - aa, .0195f + aa, d));
  return f;
}

// The paint map at p: light on the clay, highlights, ink.
static V shade(int c, const Look *k, V p, V rd, int blink, V (*toworld)(const Look *, V)) {
  V n = normal(c, p), nw = toworld(k, n), vw = mul(rd, -1);
  Face f = face(k, p, n, blink);
  V key = norm(v(-.45f, .80f, .62f)), keyo = roty(rotz(key, -k->roll), -k->yaw);  // object space, for shadows
  float ao = occlusion(c, p, n), sh = shadow(c, add(p, mul(n, .01f)), keyo);
  float wrap = clampf((dot(nw, key) + .45f) / 1.45f, 0, 1), lit = wrap * mixf(.55f, 1, sh);
  float sky = .5f + .5f * nw.y, rim = powf(1 - clampf(dot(nw, vw), 0, 1), 3) * (.16f + .26f * sky);
  float hl = clampf(dot(nw, norm(add(key, vw))), 0, 1);
  // Linear light on a channel x of the body: x * a + b.
  float a = lit * .88f + (.22f + .20f * sky) * mixf(.45f, 1, ao) + .55f * rim;
  float b = .45f * rim + .085f * powf(hl, 18) * sh;
  // The same in sRGB, as the line through a dark and a light channel.
  const float lo = .25f, hi = .85f;
  float flo = srgb(tone(linear(lo) * a + b)), fhi = srgb(tone(linear(hi) * a + b));
  float m = (fhi - flo) / (hi - lo), g = fmaxf(flo - m * lo, 0);
  float gloss = .10f * powf(hl, 10) + .04f * rim;
  return v(m / GAIN * (1 - f.ink), mixf(g, mixf(gloss, 1, f.shine), f.ink), f.ink * (1 - f.shine));
}

static V toworld(const Look *k, V p) { return rotz(roty(p, k->yaw), k->roll); }
static V toobject(const Look *k, V p) { return roty(rotz(p, -k->roll), -k->yaw); }

int main(int argc, char **argv) {
  if (argc != 4 && argc != 5) return fprintf(stderr, "usage: render <character> <open|blink> <size> [own|RRGGBB]\n"), 2;
  int c = -1, blink = !strcmp(argv[2], "blink"), n = atoi(argv[3]);
  for (int i = 0; i < COUNT; i++) if (!strcmp(argv[1], NAMES[i])) c = i;
  if (c < 0 || n < 16 || n > 4096) return fprintf(stderr, "unknown character or size\n"), 2;
  const Look *k = &LOOKS[c];
  V body = hex(argc == 5 && strcmp(argv[4], "own") ? (unsigned)strtoul(argv[4], 0, 16) : k->body), ink = ink_for(body);
  const int SS = 4;
  const float HALF = 1.12f, CAM = 7;  // half the frame at z = 0; camera distance
  unsigned char *out = malloc((size_t)n * n * 4);
#pragma omp parallel for schedule(dynamic, 4)
  for (int y = 0; y < n; y++)
    for (int x = 0; x < n; x++) {
      V sum = v(0, 0, 0);
      int hits = 0;
      for (int s = 0; s < SS * SS; s++) {
        float u = ((x + (s % SS + .5f) / SS) / n * 2 - 1) * HALF / k->scale;
        float w = (1 - (y + (s / SS + .5f) / SS) / n * 2) * HALF / k->scale + k->cy;
        V ro = v(0, k->cy, CAM), rd = norm(sub(v(u, w, 0), ro));
        V oo = toobject(k, ro), od = toobject(k, rd);
        float t = CAM - 1.8f;
        int hit = 0;
        for (int i = 0; i < 160 && t < CAM + 1.8f; i++) {
          float d = map(c, add(oo, mul(od, t)));
          if (d < .0008f) { hit = 1; break; }
          t += d * .8f;
        }
        if (!hit) continue;
        V col = shade(c, k, add(oo, mul(od, t)), rd, blink, toworld);
        if (argc == 5) col = add(add(mul(body, GAIN * col.x), v(col.y, col.y, col.y)), mul(ink, col.z));
        sum = add(sum, v(clampf(col.x, 0, 1), clampf(col.y, 0, 1), clampf(col.z, 0, 1)));
        hits++;
      }
      unsigned char *o = out + ((size_t)y * n + x) * 4;
      float inv = hits ? 255.f / hits : 0;
      o[0] = (unsigned char)(sum.x * inv + .5f);
      o[1] = (unsigned char)(sum.y * inv + .5f);
      o[2] = (unsigned char)(sum.z * inv + .5f);
      o[3] = (unsigned char)(hits * 255.f / (SS * SS) + .5f);
    }
  printf("P7\nWIDTH %d\nHEIGHT %d\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n", n, n);
  fwrite(out, 4, (size_t)n * n, stdout);
  free(out);
  return 0;
}
