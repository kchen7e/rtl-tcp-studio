import socket
import struct
import numpy as np
from scipy import signal
import sounddevice as sd

FREQ = 90_900_000        # 90.9 MHz Sea FM
SAMPLE_RATE = 1_200_000  # 1.2 MSPS
AUDIO_RATE = 48_000      # 48 kHz speakers

sock = socket.create_connection(("127.0.0.1", 1234))
_ = sock.recv(12)
sock.sendall(struct.pack(">BI", 0x02, SAMPLE_RATE))
sock.sendall(struct.pack(">BI", 0x03, 0))    # Auto gain
sock.sendall(struct.pack(">BI", 0x01, FREQ))  # Tune

stream = sd.OutputStream(samplerate=AUDIO_RATE, channels=1, dtype="float32")
stream.start()
print(f"Playing {FREQ/1e6:.1f} MHz FM in pure Python... (Ctrl+C to stop)")

prev_sample = 0j
try:
    while True:
        raw = sock.recv(131072, socket.MSG_WAITALL)
        iq = (np.frombuffer(raw, dtype=np.uint8).astype(
            np.float32) - 127.5) / 127.5
        samples = iq[0::2] + 1j * iq[1::2]

        # WBFM Demodulation: measure phase change between consecutive samples
        phase_diff = np.angle(
            samples * np.conj(np.concatenate(([prev_sample], samples[:-1]))))
        prev_sample = samples[-1]

        # Downsample from 1.2 MHz to 48 kHz audio (decimate by 25)
        audio = signal.decimate(
            phase_diff, SAMPLE_RATE // AUDIO_RATE, ftype="fir")
        stream.write((audio * 0.3).astype(np.float32))
except KeyboardInterrupt:
    pass
finally:
    stream.stop()
    sock.close()
