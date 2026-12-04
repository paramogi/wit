.POSIX:

PREFIX = /usr/local
MANPREFIX = ${PREFIX}/man
DOCPREFIX = ${PREFIX}/share/doc/wit
DOC = style.css favicon.ico README.md LICENSE

all:
	cargo build --release --locked

install: all
	mkdir -p ${DESTDIR}${PREFIX}/bin
	cp -f target/release/wit ${DESTDIR}${PREFIX}/bin
	chmod 755 ${DESTDIR}${PREFIX}/bin/wit
	mkdir -p ${DESTDIR}${DOCPREFIX}/fonts
	cp -f ${DOC} contrib/post-receive ${DESTDIR}${DOCPREFIX}
	cp -f fonts/* ${DESTDIR}${DOCPREFIX}/fonts
	mkdir -p ${DESTDIR}${MANPREFIX}/man1
	cp -f wit.1 ${DESTDIR}${MANPREFIX}/man1
	chmod 644 ${DESTDIR}${MANPREFIX}/man1/wit.1

install-nav:
	mkdir -p ${DESTDIR}${PREFIX}/bin
	cp -f contrib/nav ${DESTDIR}${PREFIX}/bin
	chmod 755 ${DESTDIR}${PREFIX}/bin/nav

uninstall:
	rm -f ${DESTDIR}${PREFIX}/bin/wit ${DESTDIR}${PREFIX}/bin/nav
	rm -f ${DESTDIR}${MANPREFIX}/man1/wit.1
	rm -rf ${DESTDIR}${DOCPREFIX}

clean:
	cargo clean

.PHONY: all install install-nav uninstall clean
