`mastered.bin`: 64 raw sectors from a disc image mastered by
the demos' disc mastering code (`demos/shared/disc.mjs`, a separate implementation of sector
EDC/ECC): 48 Form 1 data sectors, then 16 Form 2 XA-ADPCM sectors. Used to
cross-check the ECC/EDC code and the container round trips.
