# Bootloader + application image for the 256K/64K part.
ENTRY reset_handler

MEMORY FLASH 0x08000000 256K rx
MEMORY RAM   0x20000000 64K  rwx

PLACE .vectors      FLASH
PLACE .text.reset   FLASH
PLACE .text*        FLASH
PLACE .rodata*      FLASH
PLACE .ramfunc*     RAM
PLACE .data*        RAM
PLACE .bss*         RAM
