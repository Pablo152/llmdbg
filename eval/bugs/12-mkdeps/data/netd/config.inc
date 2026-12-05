# Toolchain and flags shared by every directory.
CC      ?= cc
AR      ?= ar
OPT     := -O2
CFLAGS  = $(OPT) -g -Wall -Wextra -std=c11
CFLAGS  += -D_GNU_SOURCE
INCLUDES = -I../lib -I../gen
LDFLAGS =
LIBS    = -lpthread
