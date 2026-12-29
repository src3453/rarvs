// 英語のヘルプ (1/3): MUSE・DVD・VCD・W-VHS・画像・入力画質・撮像管カメラ・OSD・テープ
export const help1: Record<string, string> = {
  "muse.enabled":
    "Encodes with the ITU-R BO.786 MUSE system, passes it through a channel and decodes it (crates/rarvs-muse). The input is fitted to the 1122×1032 processing grid and processed at 30 frames/s. While enabled, the VHS / NTSC path parameters have no effect (still-image placement and export audio still apply).",
  "muse.gpu":
    "Runs encode → channel → decode on the GPU (Slang shaders in crates/rarvs-muse). The result is nearly identical to the CPU version (rounding only, around 0.01 LSB at 8 bits). Channel noise matches the CPU statistically only, since the random generator differs. Falls back to the CPU when no usable GPU is found.",
  "muse.emphasis": "Applies linear and nonlinear emphasis on the transmit side and undoes it on receive. With this off, channel noise appears directly in the picture.",
  "muse.motion_vectors": "Estimates global pan by full search against the previous frame and sends it as a control signal. The decoder uses it for motion-compensated still-area interpolation. Off sends zero (as in real HDTV LD signals).",
  "muse.auto_motion_info": "Chooses the control signal's motion information (b16–b18) from the difference to the previous frame. Off always sends “completely still”.",
  "muse.decoder_mode":
    "Full spec mixes still areas (inter-frame / inter-field interpolation) and moving areas (intra-field) by motion detection. Simplified is always moving-area, so even still images lose resolution. All-still shows combing in moving areas.",
  "muse.motion_threshold_low": "Pixels whose frame difference (after low-pass) is below this are treated as still. Doubles on fields where the control signal specifies low sensitivity.",
  "muse.motion_threshold_high": "Pixels whose frame difference is above this are treated as moving; values between the thresholds are blended.",
  "muse.noise": "White noise on the channel (e.g. after satellite FM demodulation). It also affects sync and control signals, so raising it causes control errors and false motion detection.",
  "muse.gain_error_pct": "Channel gain error. The receiver estimates gain from the clamp line and control-signal levels and corrects it.",
  "muse.channel_filter": "Inserts a horizontal low-pass between encoder and decoder. Off means no bandwidth limiting.",
  "muse.channel_mhz": "Horizontal channel bandwidth. Set it at or below the Nyquist frequency of the 16.2 MHz sampling rate (8.1 MHz). Narrower blurs detail and affects sync and control signals.",
  "dvd.enabled":
    "Uses the DVD-Video path: the input video is encoded as a real MPEG-2 / MPEG-1 elementary stream, passes disc scratches and read errors (PI/PO ECC), is decoded and fed to the receiver through the player output. MUSE / W-VHS / Video CD take precedence. Audio and VOB/IFO navigation are not implemented.",
  "dvd.aspect":
    "Aspect ratio recorded on the disc. 16:9 is anamorphic (squeezed horizontally) and is stretched back on a 16:9 TV. On a 4:3 TV, set the output's Final screen aspect to 4:3 and Conversion to Keep aspect for letterboxing with black bars above and below.",
  "dvd.video":
    "Video codec. MPEG-2 is 720×480/576 (Main Profile @ Main Level). MPEG-1 is DVD-Video's MPEG-1 mode at 352×240/288, 4:3, with a 1.856 Mbps bitrate cap. Selecting a codec also sets the target bitrate to the standard's cap (1.856 Mbps for MPEG-1, 9.8 Mbps for MPEG-2). MPEG-1 uses no field motion compensation or GPU pixel processing; it uses half-pixel frame motion compensation.",
  "dvd.output":
    "Connection from player to receiver. Composite incurs Y/C separation cross-color; S-Video passes Y/C separated; component passes the color difference as-is. Direct (HDMI) bypasses analog encoding and applies only DAC and chroma interpolation.",
  "dvd.rate_mode":
    "Rate control method. Target bitrate follows the DVD-Video standard. Fixed Q specifies the quantizer scale directly and is non-standard: bit usage varies with the picture instead of targeting a bitrate, and playback on standards-compliant players is not guaranteed. Applies to both MPEG-1 and MPEG-2.",
  "dvd.bitrate_kbps":
    "Target video bitrate. The range is 200 kbps to 9.8 Mbps. Lower values coarsen quantization and increase block and mosquito noise. MPEG-1 mode is limited to 1.856 Mbps. In fixed Q mode it is not used for rate control and only becomes the nominal sequence-header bitrate.",
  "dvd.q":
    "Quantizer scale (1–31) for fixed Q mode. Lower is higher quality and more bits; the same Q is used for I/P/B. This mode is non-standard and does not perform target-bitrate control.",
  "dvd.gop_frames": "I-frame interval. Longer GOPs use fewer bits but spread errors and scene changes further; quality pulses periodically at I-frames.",
  "dvd.motion_search": "Motion search range [px] for P / B frames. Wider tracks faster pans but costs bits and time. 0 disables motion compensation.",
  "dvd.b_frames": "Number of B frames between anchors (I/P). More B frames save bits but add reorder delay and B-specific artifacts.",
  "dvd.field_motion":
    "Also tries MPEG-2 field motion compensation. It beats frame prediction for vertical motion and detail in interlaced material. Not used in MPEG-1 mode (frame prediction only).",
  "dvd.rate_control": "Rate-control response speed. Higher returns to the target bitrate faster but makes the quantizer move per scene, so quality “breathes”. Not used in fixed Q mode.",
  "dvd.read_error_rate":
    "Frequency of small read errors that ECC can correct. Within PI/PO correction capability they do not affect the picture. With ECC off, even a one-bit error corrupts the decode.",
  "dvd.scratch_rate": "Frequency of burst errors from scratches or fingerprints. Beyond ECC capability, the macroblocks in that span are lost.",
  "dvd.scratch_length": "Mean length [bytes] of one burst error. Longer bursts cross slices, freezing a wider area on the previous frame.",
  "dvd.scratch_density": "Fraction of bits actually corrupted inside a burst. It sets how badly the picture breaks up when ECC misses.",
  "dvd.ecc":
    "Applies DVD PI/PO error correction. Short errors are corrected; long ones are detected and sent to concealment (fill from the previous frame). Off lets every error decode corrupted.",
  "dvd.ecc_miss": "Probability of failing to detect an uncorrectable error. Missed errors decode corrupted data as-is, producing block noise and color shifts.",
  "dvd.concealment": "Fills undecodable macroblocks from the same position in the previous frame. On moving video this leaves mosaic-like trails. Off shows garbage.",
  "dvd.dac_bits": "Player video DAC bits. Fewer bits give visible banding. 8 bit is normal, 10 bit is high-end.",
  "dvd.chroma_interpolation": "Interpolates chroma when upsampling. Off uses nearest-neighbor, making color edges blocky.",
  "dvd.gpu": "Runs RGB→YUV, player output and MPEG-2 motion search on the GPU. VLC encoding and decoding stay on the CPU. Not used in MPEG-1 mode.",
  "vcd.enabled":
    "Uses the Video CD 2.0 path. The input is encoded as MPEG-1 (352×240/288, 1152 kbps), muxed into MPEG-1 System packs / PES, carried in 2324-byte CD-ROM XA Mode 2 Form 2 sectors, then read back through scratches and errors and decoded. Output is direct video, bypassing the receiver's analog processing. DVD-Video / MUSE / W-VHS take precedence. Audio is not implemented.",
  "vcd.bitrate_kbps": "Target MPEG-1 video bitrate. Video CD 2.0 specifies 1152 kbps. Lower values increase block noise.",
  "vcd.gop_frames": "I-frame interval. Video CD usually uses around 15. Longer GOPs use fewer bits but spread errors and scene changes further.",
  "vcd.motion_search": "Half-pixel motion search range [px] for P / B frames. Wider tracks faster motion but costs bits and time.",
  "vcd.b_frames": "Number of B frames between anchors (I/P). More B frames save bits but add reorder delay.",
  "vcd.rate_control": "Rate-control response speed. Higher returns to the target bitrate faster, making quality breathe per scene.",
  "vcd.concealment": "Fills undecodable macroblocks from the previous frame, limiting breakup when a sector error loses a slice.",
  "vcd.disc.read_error_rate": "Frequency of small read errors correctable by CD CIRC / EDC. Within correction capability they do not affect the picture.",
  "vcd.disc.scratch_rate": "Frequency of burst errors from scratches or fingerprints. Beyond correction capability, PES packets or slices are lost.",
  "vcd.disc.scratch_length": "Mean length [bytes] of one burst error. Longer bursts cross packs / PES and can drop a whole frame.",
  "vcd.disc.scratch_density": "Fraction of bits actually corrupted inside a burst.",
  "vcd.disc.error_correction": "Applies CD error correction (CIRC / EDC). Short errors are corrected; long ones are detected and sent to concealment. Off decodes every error corrupted.",
  "vcd.disc.ecc_miss": "Probability of missing an uncorrectable error. Missed errors decode corrupted packs as-is, producing block noise and color shifts.",
  "ced.enabled":
    "Uses the RCA SelectaVision CED path. The input is converted to a buried-subcarrier signal (1.53 MHz), cut into the groove as relief, and followed through stylus motion, capacitive readout, FM demodulation, the player's correction circuits and the receiver. Audio is not generated. MUSE / W-VHS / LaserDisc take precedence.",
  "ced.disc.start_minutes":
    "Where playback starts. The disc plays from the outside in; towards the center the groove runs slower and the recorded wavelength shrinks, so noise rises. 60 minutes is the end of a side.",
  "ced.disc.eccentricity_um":
    "Offset between the center of rotation and the center of the groove. It stretches and squeezes time once per revolution (4 frames). The arm stretcher normally cancels it.",
  "ced.disc.warp_mm":
    "Disc warp, peak to valley. As the arm rides up and down, the tip also moves along the groove and shifts the timing. The specification allows 0.5 mm.",
  "ced.disc.waviness_um":
    "Fine waviness of the surface (rms). When it is too large for the stylus to follow, the stylus lifts and bands of noise appear. Lower tracking force lifts more easily.",
  "ced.stylus.tracking_force_mg":
    "Force holding the stylus in the groove. The standard is 65 mg. A lighter stylus lifts over waviness and dust more easily and skips more often.",
  "ced.stylus.wear":
    "How far the worn electrode sits away from the groove. Short wavelengths weaken first, so the inner grooves and bright areas sink into noise first.",
  "ced.channel.cnr_db":
    "Noise from surface roughness, given at the innermost radius, 5 MHz, in a 30 kHz band. The standard is 44.5 dB.",
  "ced.channel.signal_depth_nm":
    "Height of the relief cut into the groove, peak to valley. The standard is 85 nm. Shallower relief also lets the stylus ride closer, which changes the high-frequency loss.",
  "ced.channel.audio":
    "Audio carriers cut together with the picture. No sound is played, but with NLAC off they leak into the picture as a fine pattern (sound beat).",
  "ced.player.arm_stretcher":
    "Moves the stylus arm along the groove to cancel timing errors from eccentricity and warp. With it off, the comb filter no longer lines up with the previous line and color leaks into luma.",
  "ced.player.color_pll":
    "Steers the color conversion oscillator to follow the remaining timing error. With it off, hues drift down the screen and over time.",
  "ced.player.defect_correction":
    "Replaces gaps in the carrier with the previous line. When a gap lasts more than a few lines, the picture shifts right by 0.3 µs with each repeat.",
  "ced.player.defect_threshold_db":
    "A carrier weaker than this counts as a defect. A frequency outside 2.5–8.3 MHz always does.",
  "ced.player.nlac":
    "Cancels the phase wobble that the audio carriers put on the video carrier by changing the gap between stylus and groove.",
  "ced.player.groove_correction":
    "Reads the field number on the disc (DAXI) and pushes the stylus two grooves ahead when it falls back. With it off, the same moment may repeat.",
  "ced.player.coring_ire":
    "Removes fine luma detail smaller than this. Noise drops, and so do faint textures such as grass and cloth.",
  "ced.defects.dust":
    "Dust in the grooves. Small grains make short streaks; grains of 2–5 µm can lodge under the stylus and disturb many lines. Grains wider than the groove pitch return at the same place every 4 frames.",
  "ced.defects.dust_size_um":
    "Mean dust diameter, exponentially distributed so small grains are the most common. Above 8 µm the stylus bounces; above 15 µm it can skip grooves.",
  "ced.defects.scratches":
    "Number of scratches. A scratch across the grooves shows as a short streak that creeps a little every 4 frames.",
  "ced.defects.scratch_length_mm":
    "Scratch length. A longer scratch crosses more grooves and stays on screen longer.",
  "ced.defects.scratch_width_um":
    "Scratch width. A wider scratch throws the stylus harder and the disturbance runs on for more lines.",
  "ld.enabled":
    "Uses the LaserDisc (LaserVision) path. The input is placed on the disc as a factory-recording composite; CAV/CLV rotation, radius and linear velocity select the read position; video FM (NTSC 8.1 MHz / PAL 7.1 MHz) and 24/40-bit VBI codes are written, then disc rot, dust and scratches cause dropouts before DOC, TBE, TBC and the receiver. Audio (AFM/CX/EFM) is not generated. MUSE / W-VHS take precedence.",
  "ld.disc.disc_type":
    "CAV uses one frame per revolution and the radius grows by one track pitch per frame. CLV keeps linear velocity constant and the radius grows with the square root of the frame number. CAV supports still/frame step; CLV gives longer play time per side.",
  "ld.disc.size": "12-inch discs have a 145 mm maximum program radius, 8-inch discs 96 mm. Both start at 55 mm.",
  "ld.disc.side": "Changes only the side bit in the status code; physical position and rotation direction do not change.",
  "ld.disc.track_pitch_um": "Track pitch. The standard is 1.6 µm. Wider pitch grows the radius faster per revolution and shortens play time.",
  "ld.disc.linear_velocity_mps": "CLV linear velocity. 0 selects auto (NTSC 11.0 / PAL 9.0 m/s). The standard is NTSC 10.1–11.4 and PAL 8.4–9.5 m/s.",
  "ld.disc.start_picture": "First CAV picture number. It affects only the 24/40-bit codes and the status display; physical playback always starts at 55 mm.",
  "ld.disc.chapter": "Chapter number (0–79), sent in the VBI chapter code with stop bit 1.",
  "ld.disc.cx": "CX status (DC = CX on, BA = off). Audio is not demodulated, so this only changes the code.",
  "ld.disc.audio_mode": "Status X4 (stereo 0 / mono 1 / bilingual 3 / Ch1 mono dump 8). No audio is generated.",
  "ld.disc.teletext": "Teletext status X33. No teletext signal is generated.",
  "ld.disc.copy_permitted": "Copy-permitted status X34. Off means copy prohibited.",
  "ld.channel.cnr_db": "RF carrier-to-noise ratio. Lower values add FM demodulated noise and produce snow when DOC is off.",
  "ld.channel.response_mhz": "Playback low-band bandwidth. 0 selects auto (NTSC 4.2 / PAL 5.0 MHz). Narrower softens detail.",
  "ld.channel.tbe_scale": "Scale for the standard time-base error (CAV 10→4 µs, CLV 10/12 µs p-p). 0 removes time-base error.",
  "ld.channel.tbc": "Player line TBC. Corrects time-base error and defect servo wobble against horizontal sync within its range.",
  "ld.channel.tbc_window_us": "Line-memory headroom (per side). Errors beyond it remain.",
  "ld.channel.doc": "Dropout compensation. Replaces an interval whose RF falls below the threshold with the previous line. Off leaves FM threshold noise visible.",
  "ld.channel.doc_threshold_db": "RF drop that DOC detects. Smaller values hide weaker scratches; larger values leave more snow.",
  "ld.defects.pinholes": "Press pinholes (1–8 µm). They appear as short dropout sparkles.",
  "ld.defects.dust": "Dust on the disc surface. Diameters are log-normal; each causes a dropout of chord length / linear velocity.",
  "ld.defects.dust_size_um": "Median dust diameter, log-normal (σ = 0.5), clamped to 10 µm–3 mm.",
  "ld.defects.scratches": "Number of scratches. Circumferential scratches give long continuous dropouts; radial scratches give short dropouts once per revolution.",
  "ld.defects.scratch_length_mm": "Scratch length, placed at fixed disc coordinates as points every 25 µm.",
  "ld.defects.scratch_width_um": "Scratch width. Only intervals where the read radius falls inside this band drop out.",
  "ld.defects.scratch_radial": "Probability that each scratch is radial. 0 = circumferential, 1 = radial, values between mix.",
  "ld.defects.rot_areas": "Number of disc-rot areas. Reflectivity drops inside and many tiny pinholes sparkle.",
  "ld.defects.rot_size_mm": "Rot area radius. Pinhole density scales with area.",
  "ld.defects.rot_severity": "Rot severity. Scales reflectivity loss (up to 30%) and pinhole density (2000/cm²).",
  "wvhs.enabled":
    "JVC's W-VHS (1994) HD mode (crates/rarvs-wvhs). HDTV Y, Pb, Pr are split into Sub / Main channels by odd/even field lines and turned into TCI signals at the NTSC line rate (time-compressed multiplex of 256 chroma → 768 luma), then FM-recorded simultaneously on two tracks. Chroma is line-sequential (Sub = Pb, Main = Pr).",
  "wvhs.rec_temporal": "Adds the difference from one frame earlier (inverse afterimage) when recording. Paired with the playback frame-recursive NR it lowers still-area noise by about 5 dB. Mismatched with playback it leaves inverse afterimages or trails on moving parts.",
  "wvhs.play_temporal": "Frame-recursive NR on playback. Cancels the recorder's temporal emphasis while reducing noise.",
  "wvhs.noise": "Playback RF noise (rms relative to carrier amplitude 1). After FM demodulation it is stronger at high frequencies.",
  "wvhs.channel_mhz": "Playback channel bandwidth of head and tape. Narrower softens fine patterns and edges.",
  "wvhs.sub_rf": "Playback RF level of the Sub track (odd field lines + Pb). At 0, with dropout compensation, the picture is built from Main only (vertical resolution halves and Pb disappears).",
  "wvhs.main_rf": "Playback RF level of the Main track (even field lines + Pr).",
  "wvhs.gain_mismatch_pct": "Gain error of the Main track demodulator. With CAL off it produces alternating-line brightness bands.",
  "wvhs.offset_mismatch": "Offset error of the Main track demodulator.",
  "wvhs.wow_ns": "Slow common time-base variation of both tracks. It disappears if inside the TBC correction range.",
  "wvhs.jitter_ns": "Line-by-line common jitter (random walk) of both tracks.",
  "wvhs.head_jitter_ns": "Jitter independent per head. Without TBC, tracks shift against each other and vertical lines zigzag every other line.",
  "wvhs.skew_ns": "Constant delay of Main relative to Sub (head mounting difference).",
  "wvhs.dropouts_per_field": "Mean number of dropouts per track per field.",
  "wvhs.dropout_us": "Mean dropout length. Long ones continue into the next line.",
  "wvhs.clog_rate": "Probability per field that one head starts clogging. While clogged, that track is unreadable.",
  "wvhs.clog_fields": "Mean number of fields a clog lasts.",
  "wvhs.tbc": "Per-track TBC. Measures each line's horizontal sync trailing edge and removes the offset; needed to align the two tracks.",
  "wvhs.tbc_range_us": "Line-memory headroom of the TBC. Offsets beyond it remain.",
  "wvhs.cal": "Uses the vertical-blanking CAL signal to measure and match gain and offset per track.",
  "wvhs.doc": "Envelope detection fills spans where RF drops. Luma comes from the lines above/below (the other track), chroma from two lines up. If a whole track is unreadable, the picture is built from the other track alone.",
  "wvhs.show_blanking": "Shows the vertical-blanking DATA line (a 128-bit NRZ timecode) as a single row at the top of the picture, like a monitor where the blanking data is visible. DATA sends white for 1 and black for 0, with an 8-bit tick pattern and the frame number (bit rate and position are assumptions). Only the top row is replaced; the rest of the picture is unchanged.",
  "image.fit": "How the image is fitted to the 4:3 screen. “Original size” keeps image pixels and pans to see beyond the screen. “Dot-clock locked” places each pixel at an integer number of 4fsc samples × integer lines without interpolation (640 wide → 1 sample, 320 wide → 2 samples) and aligns horizontal position to the subcarrier period; for CGA / Apple II artifact colors.",
  "source.fit":
    "How camera, video file and window capture are fitted to the screen. Stretch ignores the aspect ratio and fills the screen; Keep aspect preserves the source shape and fills the rest with bars; Crop to fill keeps the shape, fills the screen and discards the overflow (the sides when 16:9 goes to 4:3); Original size keeps the source pixels, crops the overflow at the center and surrounds a smaller picture with bars. Changing it reopens the open input (a video resumes from its current position).",
  dubs:
    "Repeats record and playback on another deck, passing the composite signal straight through without decoding. 0 is normal (one generation). The random state differs per generation, so dropouts and jitter vary, and sync, burst, resolution and color losses accumulate. Has no effect on digital (DV) recording.",
  ntsc_228:
    "Makes each NTSC line 228 cycles (912 samples) instead of 227.5, matching non-standard computer output such as CGA and Apple II. Because the subcarrier phase no longer alternates per line, pixel-stripe artifact colors stay the same on every line. Comb and 3D Y/C separation remove the color (as on real comb-filter TVs), so watch with the notch/trap.",
  "image.pixel_phase": "Samples to shift the dot-clock-locked image right. Each step changes the subcarrier phase by 90°, shifting artifact-color hue.",
  "image.zoom": "Magnification relative to the fitted size.",
  "image.pan_x": "Horizontal view position. -1 shows the left edge, 1 the right edge (a smaller image shifts left/right).",
  "image.pan_y": "Vertical view position. -1 shows the top edge, 1 the bottom.",
  "image.speed_x": "Horizontal pan speed (screen widths per second), wrapping at the edges. Motion reveals comb Y/C artifacts, lag and compression.",
  "image.speed_y": "Vertical pan speed (screen heights per second), wrapping at the edges.",
  "image.exposure_ev": "Exposure applied to HDR images such as OpenEXR (scene-linear). No effect on 8-bit images. Light above white produces comet tails and the like in the camera tube.",
  "input.enabled": "Enables input picture adjustments. Applied at the head of the pipeline to all video, with or without the camera tube.",
  "input.blur_px": "Gaussian blur (σ) from the lens or optical low-pass filter. The soft look of consumer camcorders.",
  "input.sharpness": "Luma edge sharpening (unsharp mask). Raising it adds white/black halos on both sides of edges; negative values soften detail.",
  "input.sharpness_radius_px": "Radius considered by sharpening. Larger gives thicker halos and the smeared edges of old cameras.",
  "input.sharpness_vertical": "Sharpening anisotropy. 0 = horizontal only (halos only on vertical edges, like consumer decks without 1H-delay vertical correction); 1 = equal both ways; intermediate values ramp vertical sharpening linearly.",
  "input.sharpness_coring": "Detail smaller than this is not sharpened, keeping noise from becoming gritty.",
  "input.sharpness_limit": "Upper bound on brightness added by sharpening. 0 means unlimited.",
  "input.brightness": "Brightness (added to everything).",
  "input.contrast": "Tone slope around mid-brightness.",
  "input.gamma": "Midtone brightness. Above 1 is brighter, below 1 darker.",
  "input.saturation": "Color intensity.",
  "input.hue_deg": "Hue rotation.",
  "input.color_temp": "White-balance shift. Negative goes blue (fluorescent, shade), positive red (incandescent), preserving brightness.",
  "input.tint": "Color cast. Negative toward green, positive toward magenta.",
  "camera.enabled": "Films the input with a camera tube. Placed before tape and OSD burn-in.",
  "camera.exposure_ev": "Exposure via the iris. Higher increases highlights above white, making comet tails and burn-in more likely.",
  "camera.crosstalk": "Color leakage from the tails of the dichroic prism's spectral response. Lowers color saturation.",
  "camera.flare": "Scattered light in lens and prism washing over the frame. Lifts blacks; the red tube is worst, pushing dark colors toward red.",
  "camera.registration_px": "Misregistration of the three RGB tube images. R/B shift relative to G, fringing edges; worse toward the corners.",
  "camera.shading": "Sensitivity falloff toward the edges and a per-tube tilt (color shading).",
  "camera.resolution_px": "Blur from the lens, target and electron-beam spot size.",
  "camera.target_gamma": "Photoconductive target transfer characteristic. Vidicon ≈ 0.65, Plumbicon ≈ 0.95, Saticon ≈ 1.0. Combined with gamma correction it sets overall tone.",
  "camera.dark_current": "Current that flows without light. Auto-black subtracts the average, but shading and white blemishes remain.",
  "camera.capacitive_lag": "Lag from the beam not reading all charge in one pass. Darker areas trail more.",
  "camera.photo_lag": "Fraction of slow lag from photoconductor traps. Moving subjects trail and take time to disappear.",
  "camera.photo_lag_fields": "Decay time constant of photoconductive lag (rise is half this). 60 is about one second.",
  "camera.bias_light": "Illuminates the target uniformly to reduce dark-area lag. The black level is subtracted.",
  "camera.beam_current": "Upper limit of charge read per scan (relative to white). Brighter areas above it are left unread and drag comet-like tails when moving.",
  "camera.target_saturation": "Upper limit of charge the target can hold. Larger values lengthen tails from strong highlights.",
  "camera.comet_release": "Share of the charge left over the beam current that each later scan reads out. Lower gives longer comet tails; higher makes them vanish sooner.",
  "camera.act": "ACT tube: discharges excess charge during blanking to shorten comet tails.",
  "camera.act_level": "Charge level at which ACT starts discharging.",
  "camera.hysteresis": "Target hysteresis. Light→dark and dark→light leave different values, so a faint image remains after motion.",
  "camera.hysteresis_fields": "Time constant for hysteresis to decay.",
  "camera.burn_rate": "Rate at which bright areas lose sensitivity and burn in. Moving the camera leaves a dark afterimage.",
  "camera.burn_recovery": "Rate at which burn-in recovers.",
  "camera.burn_limit": "Largest sensitivity loss burn-in can reach. Lower means fainter burn-in; 0 turns it off.",
  "camera.blemishes": "Target blemishes (dark spots) and white defects. Each tube has them in different places, so they tint color.",
  "camera.amp_drive": "Strength of first-stage tube preamplifier nonlinearity. 0 = linear.",
  "camera.amp_asymmetry": "Asymmetry of positive/negative saturation. Positive compresses highlights more, negative compresses shadows (even-order distortion).",
  "camera.noise_pct": "Preamplifier noise. Input capacitance makes it stronger at high frequencies (triangular noise); gamma makes it most visible in shadows.",
  "camera.mismatch": "Parameter spread among the three RGB tubes. γ, sensitivity, lag, dark current, beam current and so on differ per tube, tinting trails and shadows.",
  "camera.aging": "Advances tube aging as a whole: lower sensitivity and beam current; more lag, burn-in, dark current, blemishes, noise and mismatch.",
  "camera.aperture": "Aperture correction. Electrically compensates the tube's limited resolution; raising it adds edge outlines.",
  "camera.knee": "Level at which highlight compression (knee) starts.",
  "camera.knee_slope": "Slope above the knee. Smaller compresses highlights harder.",
  "camera.white_clip": "White clip level.",
  "camera.camera_gamma": "Camera gamma correction. Target γ × gamma correction ≈ 0.45 restores the original tone.",
  "timecode.enabled": "Shows the timecode on screen. Normally superimposed on the deck output, with the value read from VITC in the playback signal when present (recorded by VITC under VBI, on by default). Without VITC, or when noise makes it unreadable, it is derived from the playback position and {tcr} in the format shows T*R, as on Sony Betacam decks. Works even when the OSD is off.",
  "timecode.burn": "Burns the text into the recorded picture. The text degrades with the tape, and in search it changes to another frame's text at each noise bar. The value comes directly from the playback position, not from VITC. When off, the text is superimposed on the deck output after playback.",
  "timecode.format": "Text to show. {tcr} is TCR, or T*R when VITC cannot be read; {tc} is 00:00:00;00; {hh} {mm} {ss} {ff} are hours, minutes, seconds and frames; {frame} is the total frame count and {field} the field (1 / 2); {field:*} is * on the second field in still only, as on Betacam decks. {hh:1} drops the leading zero and {frame:6} pads to 6 digits. Example: {tcr}.{tc}{field:*}",
  "timecode.drop_frame": "Skips the numbers 00 and 01 at the start of every minute except each tenth, so that 29.97 fps NTSC stays in step with real time. When off, no numbers are skipped and the count falls about 3.6 seconds behind per hour. No effect with PAL. Also applies to VITC and OSD elements.",
  "timecode.start": "Value of the first frame, written as hours:minutes:seconds:frames. Example: 01:00:00:00. Also applies to VITC and OSD elements.",
  "timecode.margin_x": "Distance from the left or right edge to the text box. Not used when centered.",
  "timecode.margin_y": "Distance from the top or bottom edge to the text box.",
  "timecode.position": "Where the timecode appears.",
  "timecode.background": "Puts a black band behind the text. When off, only an outline is drawn.",
  "deck.enabled": "Turns pause into a tape still and enables fast forward and rewind with picture. When off, pause simply freezes the frame.",
  "deck.heads": "Changes the still picture. With standard 2 heads one field runs off its track and shows noise. Wide 2 heads stop at a low-noise position and show both fields. 4 heads read a single track with heads of the same azimuth.",
  "deck.digital_still":
    "Keeps the playback picture in the deck's memory and shows it while paused. The noise bars of a stopped tape do not appear; the tape noise at that instant stays frozen.\n" +
    "Field still: uses one field. Vertical resolution is halved, but moving scenes stay steady.\n" +
    "Frame still: uses two fields. Vertical resolution is kept, but moving objects flicker.\n" +
    "After a search or seek, the picture is stored once the tape has stopped. Tape settings changed while paused do not affect the held picture.",
  "deck.still_bits": "Tone resolution of the memory. 1980s documents describe 6 or 8 bits. Fewer bits show steps in smooth areas. 0 disables quantization.",
  "deck.tape_speed": "Changes the horizontal-sync offset between adjacent tracks (SP 1.5H, LP 0.75H, EP 0.5H), and with it the steps at track boundaries and the drum speed correction. Slower speeds use narrower tracks, so luma and chroma noise rise (LP 6 dB, EP 9.5 dB).",
  "deck.search_speed": "Multiple of normal speed. At N times, forward search crosses N−1 tracks per field and reverse crosses N+1, giving half as many noise bars. At even multiples the bars alternate between fields.",
  "deck.servo": "The capstan phase-locks to the CTL pulses, so noise bars stand still. The reel motor only regulates speed, so they drift.",
  "deck.tracking": "Shifts the heads relative to the tracks. Moves the noise in search and still; in normal play, noise spreads from one edge of the picture the further it is off.",
  "deck.tracking_shift": "After loading, seeking, searching or stopping, playback starts with tracking off by a random amount up to this value. 0 disables it. Resuming from pause does not shift.",
  "deck.auto_tracking": "Re-aligns shifted tracking automatically. It moves a little, measures RF strength and keeps going the better way, so the picture may first get worse. When off, tracking stays off until you correct it with Tracking adjustment.",
  "deck.auto_tracking_s": "Approximate time to finish aligning from a large shift.",
  "deck.blue_back": "Shows a solid blue screen while stopped. When off, the screen is black.",
  "deck.pseudo_vsync": "Inserts vertical sync derived from head switching. When off, the picture rolls when a noise bar covers vertical sync.",
  "deck.accel_ms": "Time to accelerate from standstill to 9 times normal speed.",
  "osd.enabled": "Overlays deck and camera on-screen displays (PLAY, counter, date and so on).",
  "osd.mode":
    "Direct: overlaid after all video processing (text escapes tape and receiver degradation).\nCapture stage only: overlaid after analog video processing, just before capture. Visible when capture is enabled and degraded by it.\nComposite onto deck output: mixes text synchronized into the post-tape/TBC composite signal. Text itself escapes tape but receives RF and demodulation stages; TBC residual jitter shakes its position.\nBurned into tape: recorded with the video (e.g. a camera date), degraded with the tape.\nOn the LaserDisc, CED, DVD-Video, Video CD, MUSE and W-VHS routes, Burned into tape goes into the picture before encoding, and the others are overlaid on the decoded picture.",
  "osd.markup": "Markup for the display content. See the group description above for the syntax.",
  "osd.scale": "Default text size. 1 = one dot at 2×2 pixels. The <size=> tag changes it locally.",
  "osd.width": "Character width factor. 2 is double width. The <width=> tag changes it locally and multiplies this factor.",
  "osd.height": "Character height factor. 2 is double height. The <height=> tag changes it locally and multiplies this factor.",
  "osd.letter_spacing": "Width added between characters. 16 leaves one full-width character; negative values tighten. The <spacing=> tag changes it locally.",
  "osd.line_spacing": "Height added between lines. 16 leaves one character; negative values tighten. The <leading=> tag changes it locally.",
  "osd.opacity": "Overall OSD opacity. 0 transparent, 1 opaque.",
  "osd.font":
    "Font used for display: a built-in one or a font file (.ttf / .otf / .ttc).\nRARVS OSD: letters, symbols and some kanji. jiskan16 / jiskan24: kana and JIS level 1 and 2 kanji, like a deck with a kanji ROM.\nExample: C:\\Windows\\Fonts\\msgothic.ttc (can display Japanese). Glyphs missing from the font fall back to the built-in font.",
  "osd.font_index": "Which font inside a .ttc collection to use. For msgothic.ttc, 0 = MS Gothic, 2 = MS P Gothic.",
  "osd.font_dots": "Dots per character height when drawing an external font. 16 gives kanji-ROM-like dot text; 0 draws smoothly. The built-in dot font is 16 dots.",
  "osd.smoothing":
    "How the diagonal corners of dots are smoothed. Affects external fonts drawn as dots, jiskan16 and jiskan24.\nSAA5050: the teletext character generator's method; fills diagonal corners with half dots.\nEPX (Scale2x / 3x): refines the steps without blending colours. Corners become round.\nMMPX: an improved EPX. Smooths diagonals while keeping right angles, without blending.\nOmniScale: an improved HQnx. Antialiases curves and diagonals.",
  "osd.smoothing_scale": "How finely each dot is subdivided when smoothing. SAA5050 is fixed at 2×. EPX uses the nearest of 2, 3, 4 or 6 at or below this value, and MMPX 2 or 4.",
  "osd.start_datetime": "Start date/time for {date} {time} and similar (YYYY-MM-DD HH:MM:SS). Advances with playback time.",
  "tape.enabled": "Off bypasses tape, showing the broadcast as received.",
  "tape.luma_bw_mhz": "Luma recording bandwidth. Lower blurs the picture. VHS SP ≈ 3.0 MHz; 3× mode is narrower still.",
  "tape.luma_noise_ire": "Amount of luma noise from FM demodulation, visible as grainy noise. With the FM demodulation shape, 2 matches one measured commercial SP tape on VHS.",
  "tape.luma_noise_shape":
    "Frequency shape of the luma noise. FM demodulation rises with frequency like real VHS and gives fine grain. Flat is the previous model, with more low-frequency noise and coarser, wider grain.",
  "tape.modulation_noise":
    "Noise from tape surface roughness changing the head-to-tape gap. It makes faint streaks stretched sideways, stronger in bright areas, and also varies color saturation. 1 matches one measured commercial VHS tape.",
  "tape.emphasis_db": "High-frequency boost when recording. Higher makes edge overshoot and clipping more likely.",
  "tape.emphasis_mhz": "Frequency where emphasis starts acting.",
  "tape.nonlinear_emphasis":
    "Circuit that improves long-play picture quality. It records small high-frequency detail more strongly and restores it on playback, so luma noise in flat areas drops. Auto follows the VHS standard: only for EP and LP recordings.",
  "tape.white_clip_ire": "Level where the emphasized signal is clipped. Lower crushes bright edges.",
  "tape.bearding_threshold_ire": "Level where FM overmodulation starts inverting white to black (bearding). Lower is more prone.",
  "tape.bearding_strength": "Strength of bearding (black streaks to the right of bright edges).",
  "tape.sharpness_db": "Playback edge enhancement. Negative is soft, positive sharp (ringing visible).",
  "tape.luma_eq.enabled": "Applies a parametric EQ to the played-back luma, to model how decks differ in their picture circuits. Boosting 1–2 MHz draws thick outlines around edges that build up with every dub.",
  "tape.luma_eq.bands": "Drag a point to set frequency and gain (arrow keys work too; PageUp / PageDown change Q, Shift for fine steps). Double-click a point to restore its default. The line includes “Playback peaking”.",
  "tape.chroma_bw_khz": "Bandwidth of the color-under chroma signal. Lower smears color. VHS is about 500 kHz.",
  "tape.chroma_noise_ire": "Chroma amplitude noise (rms), producing color blotches and grain.",
  "tape.chroma_phase_noise_deg": "Playback color phase wobble (rms). Hue shifts line by line.",
  "tape.chroma_lock_error_hz": "How fast the color phase drifts while the burst cannot be read, such as inside a noise band. Larger values turn the hue further below the band, and the sign sets the direction. 0 disables it.",
  "tape.chroma_lock_lines": "Time constant for the hue to return after a noise band. Larger values leave wrong colors below the band for longer.",
  "tape.chroma_crosstalk":
    "Amount of color leaking in from the neighboring tracks. 1 is the amount computed from track width and recorded wavelength; it grows at slower tape speeds and with tracking error. It shows as line-by-line stripes at color edges, or everywhere with the comb filter off.",
  "tape.chroma_comb":
    "The deck circuit that cancels color leaking from neighboring tracks by averaging with the previous line. Color blurs vertically and moves down a little with every dub.",
  "tape.chroma_delay_samples": "Color position offset relative to luma left after Y/C delay matching (1 sample ≈ 70 ns). Positive shifts color right.",
  "tape.magnetic_model":
    "Magnetic transfer characteristic. tanh saturates as the recording level rises: strong colors flatten, FM carrier/chroma intermodulation puts luma moiré over saturated colors, and loud linear audio is compressed (tape compression). Jiles–Atherton is a physical model with magnetization history (hysteresis); tape type, FM recording field and audio AC bias determine saturation. Linear has no saturation.",
  "tape.saturation_ire": "Chroma amplitude where color-under magnetic saturation begins. Lower flattens saturated colors sooner (tanh only; J-A uses the chroma record level and FM recording field).",
  "tape.rf_saturation":
    "Saturation level of the FM luma RF (carrier amplitude = 1). Lower strengthens carrier/chroma intermodulation, adding fine moiré over saturated colors (tanh only).",
  "tape.magnetic_media":
    "Tape magnetic material (J-A coefficients). Cobalt iron oxide is standard VHS/Beta tape (squareness 0.85), high-coercivity cobalt is S-VHS (0.9), metal is 8mm/Hi8 (0.92). A squarer loop saturates abruptly once the field exceeds coercivity. Audio ferric uses the paper's coefficients (rounded loop, squareness 0.26).",
  "tape.rf_drive_hc":
    "Amplitude of the field recording the FM carrier (multiple of coercivity Hc). 2 gives nominal playback RF. Too small under-magnetizes, weakening RF and raising noise; too large saturates and increases carrier/chroma intermodulation (luma moiré over saturated colors). The carrier also biases chroma, so larger records color more linearly.",
  "tape.ja_solver":
    "How J-A is solved for FM luma RF. Table lookup pre-solves fine magnetization curves at field turning points (within 1% of exact, over 10× faster). Exact integrates every sample with RK4 (slow). Chroma and audio use the same table either way.",
  "tape.ja_oversample":
    "Rate multiplier for computing FM luma recording (modulation and J-A). Low values alias harmonics of the saturated carrier, making luma shimmer (on a flat picture, 4× gives 1–2 IRE and 8× gives 0.2–0.4 IRE; small against the default 7 IRE RF noise, but visible with noise reduced). Higher is slower (8× about 1.6× the time of 4×, 16× about 3×).",
  "tape.dropout_rate": "Probability per line of a dropout (white or black horizontal streaks from missing magnetic material).",
  "tape.dropout_length":
    "Mean length of one dropout (an NTSC line is 910). It is the size of the flaw on the tape: long ones are wider than a track, so the same flaw returns slightly lower in the next field, and what runs past the end of a line continues on the next.",
  "tape.dropout_depth_um":
    "Approximate tape lift off the head during a dropout (scratch, dirt, missing coating). Loss is larger for the higher-frequency white carrier, so shallow dropouts make only whites grainy/black-streaked while deep ones lose RF and become DOC or snow. Color also thins with lift.",
  "tape.dropout_compensation": "Fills spans where RF falls below the detection level with the previous line (DOC). Off shows white streaks and snow.",
  "tape.doc_threshold_db": "RF level drop (at the center carrier) that DOC treats as a dropout. Higher leaves shallow dropouts uncompensated and visible.",
  "tape.doc_delay_samples":
    "Delay from the start of a dropout until DOC begins filling it in. Snow shows during the delay, leaving a short speck at the left end of the dropout.",
  "tape.doc_hold_samples":
    "Delay after RF returns until DOC stops filling in. The previous line's picture continues past the right end of the dropout.",
  "tape.doc_max_lines":
    "Longest stretch DOC fills in with the previous line. Longer dropouts turn to snow or gray partway through. 0 means no limit.",
  "tape.doc_noise_bars":
    "Also detects the noise bars of mistracking, cue, review, and still from the RF drop and compensates them, as studio decks do. The last readable line stretches down through the bar, then turns to snow or gray past the DOC limit.",
  "tape.doc_gray": "Fills what the previous line cannot cover (dropouts past the DOC limit, noise bars starting at the top of the picture) with gray instead of snow.",
  "tape.doc_gray_ire": "Brightness of the gray fill.",
  "tape.crease_rate": "Frequency of tape creases and folds; band-shaped noise streams down the picture. The tape lifts off the head at crease ridges (spacing), so high-carrier whites break up first.",
  "tape.crease_fields": "How long one crease stays on screen (fields; 60 ≈ 1 second).",
  "tape.scratch_rate": "Frequency of scratches running along the tape. They cross every track at the same height, so a short horizontal streak keeps flickering at the same height of the picture. Depth follows Tape lift.",
  "tape.scratch_fields": "How long one scratch stays on screen (fields; 60 ≈ 1 second).",
  "tape.head_clog_rate": "Frequency of head clogs; the whole picture briefly fills with snow. Dirt thickness in the gap acts as spacing, worse for high-carrier and slow-writing formats.",
  "transport.jitter_samples": "Line-by-line time-base wobble (rms). Vertical lines zigzag.",
  "transport.jitter_correlation": "Correlation of jitter between adjacent lines. Near 1 gives slow, undulating wobble.",
  "transport.wow_samples": "Amplitude of periodic time-base wobble; the picture sways left and right.",
  "transport.wow_hz": "Wow/flutter frequency.",
  "transport.friction_diff":
    "Difference in drum-to-tape friction between recording and playback. The middle of the picture bows sideways relative to the top and bottom. 0 turns it off.",
  "transport.head_entry_samples":
    "How far one head shifts the picture sideways at the start of its scan (top of the picture). It settles with a time constant of about 35 lines. It appears on alternate fields, so the top of the picture shimmers.",
  "transport.head_switch_lines": "How many lines above the bottom of the picture the heads switch. The switch happens partway through that line.",
  "transport.head_switch_offset": "How far the picture jumps sideways when the heads switch. Negative is left, positive is right. Caused by tape stretch or tension differences, so it jumps the same way every time. Even with the TBC on, lines stay shifted until it locks to the next sync.",
  "transport.head_switch_alternate": "Mounting offset between the two heads. The picture jumps in opposite directions on alternate fields.",
  "transport.head_switch_jitter": "How much the head-switch jump varies from field to field (rms). 0 makes every jump the same.",
  "transport.head_switch_noise": "Amount of the short streak at the moment the heads switch. 1 is the streak computed from the FM phase jump.",
  "transport.skew_samples": "Bending at the top of the picture from tape tension error (flagging).",
  "transport.tracking_error": "Tracking error. Larger makes the noise bar thicker and darker.",
  "transport.tracking_speed": "Speed at which the noise bar moves; negative moves up.",
  "transport.vertical_jitter": "Whole-picture vertical wobble (rms), like the V-jitter of cheap decks.",
  "tbc.enabled": "The player's time-base corrector. Removes jitter, wow/flutter, skew and head-switch bending. The line where the heads switch, and lines before it locks to the next sync, stay shifted at the bottom of the picture.",
  "tbc.window_samples": "Time-base offset it can correct (line-memory headroom). Excess remains.",
  "tbc.gate_samples":
    "Searches for the next sync only within this range of the previous line's sync. Narrow loses sync on sudden shifts (such as a noise bar) and holds the previous correction, shifting lines.",
  "tbc.reacquire_lines": "Lines until it widens the search and reacquires after losing sync. Larger keeps shifted lines longer.",
  "tbc.loop_gain": "How much of a sync offset it catches up in one line. 1 corrects at once; smaller values take several lines.",
  "tbc.error_rate": "Probability of false sync detection from noise (per line). A wrong position becomes the reference, so several lines jump sideways.",
  "tbc.residual_samples": "Write-clock wobble left after correction (rms).",
  "tbc.bits": "Line-memory A/D bits. Fewer bits coarsen tone. 0 means no quantization.",
  "tbc.regenerate_sync":
    "Regenerates and outputs sync and blanking. TBC-induced offsets can no longer be corrected by the receiver's AFC. Off passes the original sync (the receiver's AFC partially cancels TBC errors).",
  "rf.enabled": "Models reception through a tuner (over the air or via the antenna jack). Placement selects where it happens.",
  "rf.placement":
    "Deck → TV: the played deck's RF goes to the TV (after tape degradation).\nBroadcast → recording: a broadcast received over the air is recorded (snow and ghosts are recorded too, then suffer tape degradation).\nBoth: watch a recorded broadcast over RF; the two noise stages are independent.",
  "rf.snow_ire": "Amount of received noise (snow). The static seen with a weak signal.",
  "rf.ghost_gain": "Strength of ghosting (double image) from reflections. Negative gives an inverted ghost.",
  "rf.ghost_delay_us": "Ghost delay. Larger separates the double image further right.",
  "rf.interference_ire": "Strength of beat interference (diagonal stripes).",
  "rf.interference_mhz": "Beat frequency; changes stripe spacing and angle.",
  "rf.sound_beat": "Amount of sound carrier leaking into video; the 920 kHz beat and audio-synchronous stripes.",
  "rf.agc_enabled":
    "Models signal-level changes and the tuner's AGC. Converts to a negative-modulation envelope, applies gain, envelope-detects and clamps on blanking. Snow and beat interference occur at the receiver input, so they grow relatively as AGC raises gain on weak signals.",
  "rf.agc_mode":
    "Keyed: measures sync-tip amplitude, independent of picture content.\nPeak: follows the envelope maximum (fast attack, slow decay); snow peaks lower gain and wash out the picture.\nAverage: measures mean envelope; with negative modulation, dark scenes lower gain and contrast while bright scenes raise it and clip whites.\nFixed gain: no AGC; signal-level changes show up directly in contrast and sync depth.",
  "rf.signal_db": "Signal level (relative to nominal). Lower makes AGC raise gain, strengthening snow and interference. Beyond range, contrast drops and sync weakens until the picture rolls. Too high saturates the front end.",
  "rf.agc_time_ms": "How fast AGC follows level changes. Slow lets flutter modulate brightness; fast average AGC causes brightness waves across the picture.",
  "rf.agc_range_db": "AGC gain range (±). Weaker or stronger fields beyond it cannot be fully corrected.",
  "rf.agc_offset_db": "AGC reference offset. + gives excessive contrast (clipped whites, deep sync); − gives low contrast (shallow sync, easy loss).",
  "rf.overload_db": "Input level where the tuner front end starts distorting. Above it, sync tips and blacks crush and sync becomes unstable.",
  "rf.flutter_db": "Depth of periodic signal-level variation (flutter) from aircraft reflections and the like. If AGC cannot follow, brightness and snow pulse.",
  "rf.flutter_hz": "Flutter frequency; changes slowly as an aircraft passes.",
};
