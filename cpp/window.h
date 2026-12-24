#pragma once

#include <QtCore/QFuture>
#include <QtCore/QPromise>
#include <QtCore/QTimer>
#include <QtGui/QImage>
#include <QtQuick/QQuickView>

#include <cstdint>
#include <memory>

#include "hearth-reader/awake.h"
#include "rust/cxx.h"

namespace hearth::reader {

struct Pictures;
class Reader;
struct ReaderSetup;

// A picture that the view waits for, given from another thread.
class Reply
{
public:
    Reply();
    ~Reply();

    QFuture<QImage> picture() const { return m_picture.future(); }
    bool wanted() const { return !m_picture.isCanceled(); }
    // Copies the pixels: red, green, blue and opacity. Without any, there is no
    // picture.
    void finish(std::uint32_t width, std::uint32_t height,
                ::rust::Slice<const std::uint8_t> pixels);

private:
    QPromise<QImage> m_picture;
};

// The only window, over the whole screen.
class Window : public QQuickView
{
    Q_OBJECT

public:
    // The reader must outlive the window.
    Window(Reader &reader, ::rust::Box<Pictures> pictures);

    // False when the view cannot be loaded.
    bool open();

protected:
    // Sees every finger before the view does, which may give it to anything.
    bool event(QEvent *event) override;

private:
    void stayAwake();

    Reader &m_reader;
    Awake m_awake;
    // Runs while a page may still be read.
    QTimer m_attention;
};

std::unique_ptr<Reader> newReader(ReaderSetup setup);
std::unique_ptr<Window> newWindow(Reader &reader, ::rust::Box<Pictures> pictures);

// The languages of the system, the one it prefers first.
::rust::Vec<::rust::String> languages();

// Shows the interface in this language. The data must outlive the application.
void installTranslation(::rust::Slice<const std::uint8_t> translation);

// Has the memory of a page given back to the system as soon as it is freed: the
// allocator would keep it for later, as much as all the pages take at once. Must
// come before the threads.
void giveMemoryBack();

// Adds a typeface to those of the system. The data must outlive the
// application.
void installTypeface(::rust::Slice<const std::uint8_t> typeface);

} // namespace hearth::reader
