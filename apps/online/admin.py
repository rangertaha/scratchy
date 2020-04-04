from django.contrib import admin

from .models import Profile, ProfileUrl, Domain, Category, Message


class ProfileUrlInline(admin.TabularInline):
    model = ProfileUrl
    fk_name = "domain"


@admin.register(Domain)
class DomainAdmin(admin.ModelAdmin):
    list_display = ('name', )
    inlines = [
        ProfileUrlInline,
    ]


@admin.register(Category)
class CategoryAdmin(admin.ModelAdmin):
    list_display = ('name', )


@admin.register(Profile)
class ProfileAdmin(admin.ModelAdmin):
    list_display = ('username', 'email')


@admin.register(Message)
class MessageAdmin(admin.ModelAdmin):
    list_display = ('timestamp', 'subject')
