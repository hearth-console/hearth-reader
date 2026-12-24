#include "hearth-reader/window.h"

#include "hearth-reader/src/bridge/reader.cxxqt.h"
#include "hearth-reader/src/bridge/window.cxx.h"

#include <QtCore/QCoreApplication>
#include <QtCore/QFutureWatcher>
#include <QtCore/QLocale>
#include <QtCore/QLoggingCategory>
#include <QtCore/QTranslator>
#include <QtGui/QCursor>
#include <QtGui/QFontDatabase>
#include <QtGui/QScreen>
#include <QtQml/QQmlEngine>
#include <QtQml/QQmlError>
#include <QtQuick/QQuickAsyncImageProvider>
#include <QtQuick/QQuickItem>

#include <malloc.h>

#include <chrono>
#include <utility>

namespace hearth::reader {

namespace {

Q_LOGGING_CATEGORY(lcWindow, "hearth.reader.window")

// Whoever did not touch anything for this long does not read any more.
constexpr std::chrono::minutes LONGEST_PAGE { 10 };

// In bytes: less than a page takes, and more than all the rest.
constexpr int LARGE = 1 << 20;

class PictureResponse : public QQuickImageResponse
{
public:
    explicit PictureResponse(QFuture<QImage> picture)
    {
        connect(&m_picture, &QFutureWatcher<QImage>::finished, this,
                &QQuickImageResponse::finished);
        m_picture.setFuture(std::move(picture));
    }

    QQuickTextureFactory *textureFactory() const override
    {
        const QFuture<QImage> picture = m_picture.future();
        return picture.resultCount() > 0
            ? QQuickTextureFactory::textureFactoryForImage(picture.result())
            : nullptr;
    }

    QString errorString() const override
    {
        const QFuture<QImage> picture = m_picture.future();
        return picture.resultCount() > 0 ? QString() : QStringLiteral("no picture");
    }

    void cancel() override { m_picture.cancel(); }

private:
    QFutureWatcher<QImage> m_picture;
};

// `image://reader/<address>`, as `src/gallery.rs` writes the addresses.
class PictureProvider : public QQuickAsyncImageProvider
{
public:
    explicit PictureProvider(::rust::Box<Pictures> pictures)
        : m_pictures(std::move(pictures))
    {
    }

    QQuickImageResponse *requestImageResponse(const QString &id, const QSize &) override
    {
        auto reply = std::make_unique<Reply>();
        auto *response = new PictureResponse(reply->picture());
        m_pictures->read(id.toStdString(), std::move(reply));
        return response;
    }

private:
    ::rust::Box<Pictures> m_pictures;
};

} // namespace

Reply::Reply()
{
    m_picture.start();
}

Reply::~Reply()
{
    m_picture.finish();
}

void Reply::finish(std::uint32_t width, std::uint32_t height,
                   ::rust::Slice<const std::uint8_t> pixels)
{
    if (pixels.empty()) {
        return;
    }
    const QImage picture(pixels.data(), static_cast<int>(width), static_cast<int>(height),
                         4 * static_cast<qsizetype>(width), QImage::Format_RGBA8888_Premultiplied);
    m_picture.addResult(picture.copy());
}

Window::Window(Reader &reader, ::rust::Box<Pictures> pictures)
    : m_reader(reader)
{
    setColor(Qt::black);
    setCursor(Qt::BlankCursor);
    setResizeMode(QQuickView::SizeRootObjectToView);
    engine()->addImageProvider(QStringLiteral("reader"), new PictureProvider(std::move(pictures)));
    m_attention.setSingleShot(true);
    m_attention.setInterval(LONGEST_PAGE);
}

bool Window::open()
{
    setInitialProperties({ { QStringLiteral("reader"), QVariant::fromValue(&m_reader) } });
    setGeometry(screen()->geometry());
    loadFromModule("Hearth.Reader", "Main");
    if (!rootObject()) {
        for (const QQmlError &error : errors()) {
            qCCritical(lcWindow) << error;
        }
        return false;
    }
    connect(&m_reader, &Reader::changed, this, [this] {
        m_attention.start();
        stayAwake();
    });
    connect(&m_attention, &QTimer::timeout, this, &Window::stayAwake);
    connect(&m_reader, &Reader::left, qApp, &QCoreApplication::quit);
    showFullScreen();
    return true;
}

bool Window::event(QEvent *event)
{
    if (event->type() == QEvent::TouchBegin || event->type() == QEvent::TabletPress) {
        m_reader.touched();
    }
    return QQuickView::event(event);
}

void Window::stayAwake()
{
    m_awake.keep(m_attention.isActive() && m_reader.page() == Reading::Page::Pages);
}

std::unique_ptr<Reader> newReader(ReaderSetup setup)
{
    return std::make_unique<Reader>(std::move(setup));
}

std::unique_ptr<Window> newWindow(Reader &reader, ::rust::Box<Pictures> pictures)
{
    return std::make_unique<Window>(reader, std::move(pictures));
}

::rust::Vec<::rust::String> languages()
{
    ::rust::Vec<::rust::String> languages;
    for (const QString &language : QLocale::system().uiLanguages()) {
        languages.push_back(language.toStdString());
    }
    return languages;
}

void installTranslation(::rust::Slice<const std::uint8_t> translation)
{
    auto *translator = new QTranslator(qApp);
    if (translator->load(translation.data(), static_cast<int>(translation.size()))) {
        QCoreApplication::installTranslator(translator);
    }
}

void giveMemoryBack()
{
    if (mallopt(M_MMAP_THRESHOLD, LARGE) == 0) {
        qCWarning(lcWindow) << "the memory of the pages will not be given back at once";
    }
}

void installTypeface(::rust::Slice<const std::uint8_t> typeface)
{
    QFontDatabase::addApplicationFontFromData(
        QByteArray::fromRawData(reinterpret_cast<const char *>(typeface.data()),
                                static_cast<qsizetype>(typeface.size())));
}

} // namespace hearth::reader
