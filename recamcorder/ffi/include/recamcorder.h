/* reCamcorder: a simulated camcorder for games. See ../../README.md.
 *
 * Units: metres, seconds, degrees. Angles are positive up (pitch), to the right
 * (yaw) and clockwise (roll), seen from behind the camcorder.
 *
 * Functions that can fail return 0 on success and a negative RECAM_ERROR_*;
 * recam_last_error() has the text. Every function may be called from any
 * thread, except that nothing may use a camera during or after recam_destroy().
 */
#ifndef RECAMCORDER_H
#define RECAMCORDER_H

#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

/* Changes when a struct or a function does; compare it with recam_abi_version(). */
#define RECAM_ABI_VERSION 4

#define RECAM_ERROR_ARGUMENT (-1)
#define RECAM_ERROR_SETTINGS (-2)
#define RECAM_ERROR_PANIC (-3)

/* What the host can draw. The camera leaves out what is missing. */
#define RECAM_DEPTH_BLUR 1u  /* blur by the depth of each pixel */
#define RECAM_LENS 2u        /* distortion, dark corners, digital zoom, glare */
#define RECAM_EXPOSURE 4u    /* gain and noise */
#define RECAM_SMEAR 8u       /* streaks of the CCD */
#define RECAM_LAMPS 16u      /* infrared lamp and video light */
#define RECAM_HDR 32u        /* the picture is linear and not clipped at white */
#define RECAM_MOTION_BLUR 64u /* blur by the movement during recam_output.shutter */
#define RECAM_ALL_FEATURES 127u

#define RECAM_PROBES 9

typedef struct recam_camera recam_camera;

typedef struct recam_input {
    double clock;         /* local time as seconds since 1970 */
    double tape_seconds;  /* tape counter; negative = the camera counts itself */
    float dt;             /* time since the last frame */
    float aim_pitch;      /* where the player looks */
    float aim_yaw;
    float ground_speed;   /* m/s */
    float fall_speed;     /* m/s, positive = down */
    float air_speed;      /* m/s */
    float facing;         /* how far that is forwards, -1..1 */
    float zoom;           /* lever, -1 (wide) .. 1 (long) */
    float focus;          /* steps by which the focus ring was turned since the last frame,
                             positive = farther; for the setting manual_focus */
    float level;          /* mean linear brightness of the picture recorded last, with
                             the exposure applied; negative = as pushed to the tape.
                             Of its middle fifth each way if the setting ae_whole is off */
    float impact;         /* a hit that the speeds do not show (damage, a blast), 0..1;
                             hard landings and crashes are found from the speeds */
    int32_t on_ground;
    int32_t under_water;
    int32_t outdoors;     /* nothing but sky above */
    int32_t recording;
} recam_input;

typedef struct recam_output {
    float pitch;          /* to add to the aim */
    float yaw;
    float roll;
    float down;           /* camera below the eyes, m */
    float fov;            /* horizontal angle of view of the 4:3 picture */
    float digital;        /* enlarge the finished picture by this */
    float magnification;
    float zoom_at;        /* 0..1 optical, above 1 digital */
    float focus;          /* distance in focus, 1/m */
    float blur;           /* diameter in 4:3 picture widths per 1/m out of focus */
    float iris;           /* how far it is open, 0..1; the round lens cuts the
                             corners of its shape when open, see iris_blades */
    float af_reach;       /* how far the points of the autofocus reach, see recam_probe_place */
    float gain;           /* factor for the linear picture */
    float noise;          /* rms to add after it */
    float shutter;        /* s; 0 = no motion blur */
    float distortion;     /* k of r (1 + k r^2) / (1 + k), r = 1 in the corners */
    float vignette;       /* light missing in the corners, grows with r^2 */
    float glare;          /* around bright spots, in the shape of the iris; 1 = as designed */
    float glare_knee;     /* how far below white (1) the glare and the flare set in, 0..1 */
    float flare;          /* ghosts of bright spots, 1 = as designed */
    float dirt;           /* on the front of the lens, 1 = as designed */
    float lens_x;         /* middle of the lens in the drawn picture, in half picture */
    float lens_y;         /* heights to the right and down. The stabiliser moves it, and
                             the ghosts and the dirt with it */
    float smear;          /* vertical streaks of the CCD, 1 = as designed */
    float smear_threshold; /* linear light from which they start, 1 = white, up to 8 */
    float smear_length;   /* how far they reach up and down, in picture heights */
    float infrared;       /* lamps, 1 = as designed */
    float light;
    float shock;          /* how hard the tape was hit in this frame, 0..1, 0 = not. The
                             tape on the CPU shows it by itself */
    float shock_time;     /* how long that lasts, 1 = as designed */
    int32_t searching;    /* the autofocus is looking for the subject */
    int32_t night;        /* night vision: one colour */
    int32_t iris_blades;  /* shape of the blur and the glare: 2 = a diamond, 3..12 = a
                             regular polygon with as many corners, round when open */
} recam_output;

/* One point of the autofocus frame. */
typedef struct recam_probe {
    float metres;         /* infinity = sky */
    float light;          /* falling there without the lamps, 0..1 linear */
} recam_probe;

uint32_t recam_abi_version(void);

/* NULL on failure (then recam_last_error(NULL, ...) tells why). */
recam_camera *recam_create(uint32_t features, uint64_t seed);
void recam_destroy(recam_camera *camera);

/* Copies the text of the last error, with an ending zero. Returns the size it
 * needs. `camera` may be NULL for errors of recam_create() on this thread. */
uint32_t recam_last_error(const recam_camera *camera, char *text, uint32_t size);

/* JSON of the fields of Settings in recamcorder/core/src/camera/mod.rs, like
 * {"zoom_max":20,"steady":false}. Missing fields get their defaults.
 * "picture" says what is shown: 0 = played back from the tape, 1 = the
 * viewfinder, 2 = the composite video output of the camera. With 1 and 2
 * nothing is recorded. The tape on the CPU follows it; a host that runs the
 * tape on the GPU leaves it out itself. */
int32_t recam_set_settings(recam_camera *camera, const char *json);

/* The tape: `knobs` is JSON like {"format_index":0,"wear":20,"noise":20},
 * `params` JSON of single RARVS parameters on top of it, or NULL. */
int32_t recam_set_tape(recam_camera *camera, const char *knobs, const char *params);

/* Taken up again after a pause: start from rest. */
int32_t recam_rest(recam_camera *camera);
/* The autofocus looks for the subject again; with manual_focus it works once. */
int32_t recam_refocus(recam_camera *camera);

/* Once per frame. */
int32_t recam_step(recam_camera *camera, const recam_input *input, recam_output *output);

/* Point i of the autofocus frame lies in the direction
 *   forward + right * x * reach + up * y * reach, reach = tan(fov / 2) * af_reach
 * with x and y from recam_probe_place(). Send all RECAM_PROBES points about 20
 * times a second. */
int32_t recam_probe_place(uint32_t index, float *x, float *y);
int32_t recam_set_probes(recam_camera *camera, const recam_probe *probes, uint32_t count);

/* The text of the display for a picture of this size (RARVS OSD markup), for
 * hosts that run the tape on the GPU. `stamp` = 1 gets the date, which is
 * recorded with the picture; 0 the rest, which is added after the tape. Returns
 * the size it needs with the ending zero, 0 when the display is off. */
uint32_t recam_osd(const recam_camera *camera, uint32_t width, uint32_t height, int32_t stamp, char *text, uint32_t size);

/* The tape on the CPU, optional. It runs on threads of its own at the field
 * rate of the TV standard, whatever the frame rate of the host. The display is
 * drawn into the picture. */
#define RECAM_BGRA 1u       /* otherwise RGBA, 8 bits, sRGB */
#define RECAM_BOTTOM_UP 2u  /* first row at the bottom */

/* Size of the pictures that come back. */
int32_t recam_picture_size(const recam_camera *camera, uint32_t *width, uint32_t *height);
/* The 4:3 picture in any size; `stride` in bytes, 0 = without gaps. */
int32_t recam_push_picture(recam_camera *camera, const uint8_t *pixels, uint32_t width, uint32_t height, uint32_t stride, uint32_t flags);
/* Copies the newest picture if it is newer than *serial (start with 0).
 * Returns 1 if it did, 0 if there is none. */
int32_t recam_pull_picture(recam_camera *camera, uint8_t *pixels, uint32_t size, uint32_t stride, uint32_t flags, uint64_t *serial);

/* Replaces interleaved samples by what the microphone and the tape make of them. */
int32_t recam_process_sound(recam_camera *camera, float *samples, uint32_t frames, uint32_t channels, uint32_t rate);

#ifdef __cplusplus
}
#endif

#endif
