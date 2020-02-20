from django.contrib import admin

from .models import Profile, Subscription, Billing
from apps.people.models import Person


class SubscriptionInline(admin.TabularInline):
    model = Subscription
    fk_name = "profile"


class PersonInline(admin.TabularInline):
    model = Person.profiles.through
    extra = 3


@admin.register(Profile)
class ProfileAdmin(admin.ModelAdmin):
    list_display = ('id',)
    # actions = ['scan']
    inlines = [
        SubscriptionInline,
        PersonInline,
    ]

    # def scan(self, request, queryset):
    #     # queryset.save()
    #     pass
    # scan.short_description = 'Scan the Internet for user\'s information'


@admin.register(Subscription)
class SubscriptionAdmin(admin.ModelAdmin):
    list_display = ('id', 'name')


@admin.register(Billing)
class BillingAdmin(admin.ModelAdmin):
    list_display = ('id', 'name')
