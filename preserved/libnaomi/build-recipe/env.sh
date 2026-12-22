# The original setup/env.sh, as plain variables.
B=/opt/toolchains/naomi
export NAOMI_BASE=$B NAOMI_SH_BASE=$B/sh-elf NAOMI_ARM_BASE=$B/arm-eabi NAOMI_SH_GCC_VER=9.4.0 NAOMI_ARM_GCC_VER=8.5.0
for t in CC:gcc CPP:g++ LD:ld AS:as AR:ar OBJCOPY:objcopy OBJDUMP:objdump; do
  export NAOMI_SH_${t%%:*}=$B/sh-elf/bin/sh-elf-${t#*:}
  [ $t = CPP:g++ ] || export NAOMI_ARM_${t%%:*}=$B/arm-eabi/bin/arm-eabi-${t#*:}
done
