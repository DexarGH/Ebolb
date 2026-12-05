#!/bin/bash
sudo gdb -batch-silent -p $(pidof cs2) -ex "call (void*)dlopen(\"$PWD/target/release/libebolb.so\", 2)"
